import { createHash } from 'node:crypto';
import { writeFileSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { verifyFfmpegDirectory } from './verify-ffmpeg.mjs';

const appRoot = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = resolve(appRoot, '..');
const pkg = JSON.parse(readFileSync(resolve(appRoot, 'package.json'), 'utf8'));
const tauriConf = JSON.parse(
  readFileSync(resolve(appRoot, 'src-tauri', 'tauri.conf.json'), 'utf8'),
);
const cargoToml = readFileSync(resolve(appRoot, 'src-tauri', 'Cargo.toml'), 'utf8');
const cargoVerMatch = cargoToml.match(/^version\s*=\s*"([^"]+)"/m);

if (!cargoVerMatch || pkg.version !== tauriConf.version || pkg.version !== cargoVerMatch[1]) {
  throw new Error(
    `版本号不一致: package.json=${pkg.version}, tauri.conf.json=${tauriConf.version}, Cargo.toml=${cargoVerMatch?.[1]}`,
  );
}

const version = pkg.version;
const cargoTargetDirectory = process.env.CARGO_TARGET_DIR
  ? resolve(appRoot, process.env.CARGO_TARGET_DIR)
  : resolve(appRoot, 'src-tauri', 'target');
const releaseRoot = resolve(cargoTargetDirectory, 'release');
const outDir = resolve(
  process.argv[2] ?? resolve(releaseRoot, 'bundle', 'manager'),
);
const shadowPack = [
  process.env.SHADOW_PACK_EXE,
  process.env.LOCALAPPDATA && resolve(process.env.LOCALAPPDATA, 'THE SHADOW Manager/shadow-pack.exe'),
  resolve(repoRoot, '../shadowstarter/src-tauri/target/release/shadow-pack.exe'),
  'C:/_MY_WORK/shadowstarter/src-tauri/target/release/shadow-pack.exe',
].find(path => path && existsSync(path));
if (!shadowPack) throw new Error('请安装 THE SHADOW Manager 或设置 SHADOW_PACK_EXE');

const files = [
  [resolve(releaseRoot, 'shadowencoder.exe'), 'app/ShadowEncoder.exe'],
  [resolve(releaseRoot, 'shadowencoder-cli.exe'), 'app/shadowencoder-cli.exe'],
  [resolve(releaseRoot, 'libmpv-2.dll'), 'app/libmpv-2.dll'],
  [resolve(repoRoot, 'LICENSE'), 'app/LICENSE'],
  [resolve(repoRoot, 'THIRD_PARTY_NOTICES.md'), 'app/THIRD_PARTY_NOTICES.md'],
];

for (const [src] of files) {
  if (!existsSync(src)) {
    throw new Error(`缺少 Manager 打包输入文件: ${src}`);
  }
}

const toolDir = resolve(repoRoot, 'ffmpeg/win');
verifyFfmpegDirectory(toolDir, '共享媒体工具验证');
function git(...args) {
  const proc = spawnSync('git', args, { cwd: repoRoot, encoding: 'utf8' });
  if (proc.status !== 0) throw new Error(proc.stderr || '无法检查 Git 状态');
  return proc.stdout.trim();
}
const gitHead = git('rev-parse', 'HEAD');
if (git('status', '--porcelain')) throw new Error('请从干净的工作树打包');
const sha = path => createHash('sha256').update(readFileSync(path)).digest('hex');

const stage = mkdtempSync(resolve(tmpdir(), 'shadowencoder-mgr-'));
try {
  mkdirSync(resolve(stage, 'app'), { recursive: true });
  for (const [src, rel] of files) {
    copyFileSync(src, resolve(stage, rel));
  }

  // Headless probe smoke check directly from staged payload outside repo!
  const probe = spawnSync(resolve(stage, 'app', 'ShadowEncoder.exe'), ['--shadow-self-test', '--json'], {
    cwd: resolve(stage, 'app'),
    env: { ...process.env, APPDATA: resolve(stage, 'probe'),
      SHADOW_RUNTIME_FFMPEG: resolve(toolDir, 'ffmpeg.exe'),
      SHADOW_RUNTIME_FFPROBE: resolve(toolDir, 'ffprobe.exe') },
    encoding: 'utf8',
    windowsHide: true,
  });
  if (probe.status !== 0) {
    throw new Error(`ShadowEncoder 自检探针失败 (${probe.status}): ${probe.stdout} ${probe.stderr}`);
  }
  const report = JSON.parse(probe.stdout.trim());
  if (!report.ok || report.checks.length !== 6 || !report.checks.every(c => c.ok) || report.productId !== 'shadowencoder' || report.version !== version) {
    throw new Error(`自检 JSON 校验失败: ${probe.stdout.trim()}`);
  }
  console.log(`[shadowencoder] staged self-test OK: ${probe.stdout.trim()}`);

  rmSync(resolve(stage, 'probe'), { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  const pack = spawnSync(
    shadowPack,
    [
      'pack',
      '--product',
      'shadowencoder',
      '--version',
      version,
      '--package',
      'app',
      '--label',
      '主程序',
      '--input',
      stage,
      '--license',
      'app/LICENSE',
      '--commit',
      gitHead,
      '--out',
      outDir,
    ],
    { stdio: 'inherit' },
  );
  if (pack.status !== 0) {
    throw new Error(`shadow-pack 失败 (exit=${pack.status})`);
  }
  const meta = JSON.parse(readFileSync(resolve(outDir, 'shadowencoder-' + version + '-app.report.json'), 'utf8'));
  const { packageId, label, packageVersion, required, unpackedSize, archiveFilename, archiveSha256, parts } = meta;
  const archive = resolve(outDir, archiveFilename);
  const audit = spawnSync(shadowPack, ['audit-archive', '--archive', archive, '--kind', 'app',
    '--id', pkg.name, '--version', version, '--package', 'app', '--launch-path', 'app/ShadowEncoder.exe',
    '--expected-sha256', archiveSha256, '--json'], { stdio: 'inherit' });
  if (audit.status !== 0 || sha(archive) !== archiveSha256) throw new Error('Manager 归档审计失败');
  const manifest = {
    schemaVersion: 1, kind: 'app', distribution: 'manager', id: pkg.name, version, tag: 'v' + version,
    arch: 'x64', platform: 'windows', buildCommit: gitHead, buildDirty: false,
    builtAt: meta.builtAt, preEncrypted: false,
    releaseNotes: '修复新机未下载模型时的环境提示。恢复五款 CUDA 超分模型，在模型管理安装 Encoder CUDA 并按需从上游下载代码和权重。HYPIR 限非商业使用。保留 FFmpeg 9 和 ONNX Runtime DirectML 1.24.3 支持。',
    runtimeDeps: [
      { runtimeId: 'ffmpeg', required: true, minVersion: '9.0.0', purpose: '视频转码与素材探测' },
      { runtimeId: 'onnx-dml', required: false, minVersion: '1.24.3', purpose: '原生 DirectML 超分推理' },
      { runtimeId: 'encoder-cuda', required: false, minVersion: '1.0.0', purpose: '五款 CUDA 超分模型专用 Python 3.13 与 PyTorch 2.11.0+cu128' },
    ],
    packages: [{ packageId, label, packageVersion, required, unpackedSize, archiveFilename, archiveSha256, parts }],
  };
  if (git('rev-parse', 'HEAD') !== gitHead || git('status', '--porcelain')) throw new Error('打包期间工作树发生变化');
  writeFileSync(resolve(outDir, 'shadow-release.json'), JSON.stringify(manifest, null, 2) + '\n');
  writeFileSync(resolve(outDir, 'SHA256SUMS.txt'), [archiveFilename, 'shadow-release.json']
    .map(file => sha(resolve(outDir, file)) + '  ' + file + '\n').join(''));
} finally {
  rmSync(stage, { recursive: true, force: true });
}
