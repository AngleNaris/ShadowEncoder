//! RGBA packet relay for the single-video-stream NUT that our FFmpeg decoder emits.
//! Frame headers (including timestamps and checksums) are forwarded verbatim.
use std::io::{self, Read, Write};

const ID: &[u8] = b"nut/multimedia container\0";
const MAIN: [u8; 8] = [0x4e, 0x4d, 0x7a, 0x56, 0x1f, 0x5f, 0x04, 0xad];
const CODED_PTS: u64 = 8;
const STREAM: u64 = 16;
const SIZE: u64 = 32;
const CHECKSUM: u64 = 64;
const RESERVED: u64 = 128;
const SIDE_DATA: u64 = 256;
const HEADER: u64 = 1024;
const MATCH: u64 = 2048;
const CODED: u64 = 4096;
const INVALID: u64 = 8192;

#[derive(Clone, Copy, Default)]
struct FrameCode {
    flags: u64,
    mul: u64,
    size: u64,
    reserved: u64,
    header: u64,
}

type Result<T> = std::result::Result<T, String>;
fn io_err(e: io::Error) -> String {
    format!("NUT 管道读写失败：{e}")
}

fn var(r: &mut impl Read, bytes: &mut Vec<u8>) -> Result<u64> {
    let mut n = 0u64;
    for _ in 0..10 {
        let mut b = [0];
        r.read_exact(&mut b).map_err(io_err)?;
        bytes.push(b[0]);
        n = n
            .checked_mul(128)
            .and_then(|v| v.checked_add(u64::from(b[0] & 127)))
            .ok_or("NUT 变量整数超出范围")?;
        if b[0] < 128 {
            return Ok(n);
        }
    }
    Err("NUT 变量整数过长".into())
}

fn table(mut data: &[u8]) -> Result<[FrameCode; 256]> {
    let mut scratch = Vec::new();
    let mut next = || {
        scratch.clear();
        var(&mut data, &mut scratch)
    };
    let version = next()?;
    if !(2..=4).contains(&version) {
        return Err("不支持的 NUT 版本".into());
    }
    if version > 3 {
        next()?;
    }
    if next()? != 1 {
        return Err("抠图管道只接收一条原始视频流".into());
    }
    next()?; // syncpoint distance
    let bases = next()?;
    if !(1..=16).contains(&bases) {
        return Err("无效的 NUT 时间基".into());
    }
    for _ in 0..bases {
        next()?;
        next()?;
    }
    let mut codes = [FrameCode {
        flags: INVALID,
        ..Default::default()
    }; 256];
    let (mut mul, mut header) = (1, 0);
    let mut index = 0;
    while index < 256 {
        let flags = next()?;
        let fields = next()?;
        if fields > 32 {
            return Err("无效的 NUT 帧表".into());
        }
        if fields >= 1 {
            next()?;
        } // signed PTS delta, no need to decode it
        if fields >= 2 {
            mul = next()?;
        }
        if fields >= 3 && next()? != 0 {
            return Err("发现额外 NUT 流".into());
        }
        let size = if fields >= 4 { next()? } else { 0 };
        let reserved = if fields >= 5 { next()? } else { 0 };
        let count = if fields >= 6 {
            next()?
        } else {
            mul.checked_sub(size).ok_or("NUT 帧表尺寸错误")?
        };
        if fields >= 7 {
            next()?;
        }
        if fields >= 8 {
            header = next()?;
        }
        for _ in 8..fields {
            next()?;
        }
        if count == 0 || count > 256 {
            return Err("无效 NUT 帧表重复长度".into());
        }
        for offset in 0..count {
            if index == b'N' as usize {
                index += 1;
            }
            let target = codes.get_mut(index).ok_or("NUT 帧表越界")?;
            *target = FrameCode {
                flags,
                mul,
                size: size.checked_add(offset).ok_or("NUT 帧大小溢出")?,
                reserved,
                header,
            };
            index += 1;
        }
    }
    Ok(codes)
}

pub(super) fn relay(
    mut input: impl Read,
    mut output: impl Write,
    frame_bytes: usize,
    mut frame: impl FnMut(&mut [u8], u64) -> Result<()>,
) -> Result<u64> {
    let mut id = vec![0; ID.len()];
    input.read_exact(&mut id).map_err(io_err)?;
    if id != ID {
        return Err("FFmpeg 未返回 NUT 原始帧".into());
    }
    output.write_all(ID).map_err(io_err)?;
    let mut codes = None;
    let mut pixels = vec![0u8; frame_bytes];
    let mut count = 0;
    let mut head = Vec::with_capacity(64);
    let mut payload = Vec::new();
    loop {
        let mut byte = [0];
        if input.read(&mut byte).map_err(io_err)? == 0 {
            break;
        }
        head.clear();
        head.push(byte[0]);
        if byte[0] == b'N' {
            let mut code = [b'N'; 8];
            input.read_exact(&mut code[1..]).map_err(io_err)?;
            head.extend_from_slice(&code[1..]);
            let size = var(&mut input, &mut head)?;
            if !(4..=1024 * 1024).contains(&size) {
                return Err("NUT 元数据包大小异常".into());
            }
            if size > 4096 {
                let mut crc = [0; 4];
                input.read_exact(&mut crc).map_err(io_err)?;
                head.extend_from_slice(&crc);
            }
            payload.resize(size as usize, 0);
            input.read_exact(&mut payload).map_err(io_err)?;
            if code == MAIN {
                codes = Some(table(&payload)?);
            }
            output
                .write_all(&head)
                .and_then(|_| output.write_all(&payload))
                .map_err(io_err)?;
            continue;
        }
        let code = codes.as_ref().ok_or("缺少 NUT 帧表")?[byte[0] as usize];
        let mut flags = code.flags;
        if flags & INVALID != 0 {
            return Err("无效 NUT 帧代码".into());
        }
        if flags & CODED != 0 {
            flags ^= var(&mut input, &mut head)?;
        }
        if flags & STREAM != 0 && var(&mut input, &mut head)? != 0 {
            return Err("发现意外 NUT 流".into());
        }
        if flags & CODED_PTS != 0 {
            var(&mut input, &mut head)?;
        }
        let mut size = code.size;
        if flags & SIZE != 0 {
            let msb = var(&mut input, &mut head)?;
            size = msb
                .checked_mul(code.mul)
                .and_then(|x| x.checked_add(size))
                .ok_or("NUT 帧大小溢出")?;
        }
        if flags & MATCH != 0 {
            var(&mut input, &mut head)?;
        }
        let header = if flags & HEADER != 0 {
            var(&mut input, &mut head)?
        } else {
            code.header
        };
        let reserved = if flags & RESERVED != 0 {
            var(&mut input, &mut head)?
        } else {
            code.reserved
        };
        if reserved > 32 {
            return Err("NUT 帧保留字段过长".into());
        }
        for _ in 0..reserved {
            var(&mut input, &mut head)?;
        }
        if flags & CHECKSUM != 0 {
            let mut crc = [0; 4];
            input.read_exact(&mut crc).map_err(io_err)?;
            head.extend_from_slice(&crc);
        }
        if flags & SIDE_DATA != 0 || (header != 0 && size <= 4096) || size != frame_bytes as u64 {
            return Err(format!(
                "NUT RGBA 帧规格变化（预期 {frame_bytes} 字节，收到 {size} 字节）"
            ));
        }
        input.read_exact(&mut pixels).map_err(io_err)?;
        frame(&mut pixels, count)?;
        output
            .write_all(&head)
            .and_then(|_| output.write_all(&pixels))
            .map_err(io_err)?;
        count += 1;
    }
    if count == 0 {
        return Err("没有可处理的视频帧".into());
    }
    output.flush().map_err(io_err)?;
    Ok(count)
}
