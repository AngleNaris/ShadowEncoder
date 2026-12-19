import { toOutputSettings, normalizeOutputForm } from '../components/OutputSettings';
import { getVideoInfo, screenshotFrame, exportGif, exportWebp, exportImageSequence, exportSegment } from './ffmpeg';
import { DEFAULT_EXPORT_DIMENSIONS } from './outputDimensions';
import { applyOutputOverride, type WorkflowOutputOverride } from './workflowOutput';
import { isImagePath, isVideoPath, isVisualMediaPath } from './mediaExtensions';
import { upscaleStatus, upscaleRun, resolveUpscaleModelSelection } from './upscale';
import { mattingStatus, mattingRun, MATTING_MODEL_META, isMattingSupportedPath } from './matting';
import { composeAlphaVideo, decomposeAlphaVideo, resolveAlphaEncodingSelection, coerceAlphaRange, getAlphaCapabilities } from './alpha';
import type { Preset } from './presetStorage';

export type MediaAction = 'screenshot' | 'gif' | 'webp' | 'segment' | 'sequence' | 'alpha' | 'upscale' | 'matting';

export function mediaFilter(kind: MediaAction) {
  return kind === 'upscale' ? isVisualMediaPath : kind === 'matting' ? isMattingSupportedPath : isVideoPath;
}

// 流程和 Agent 使用启动时的预设快照，不读取工作页上的临时选择。
export async function runMediaAction(kind: MediaAction, file: string, preset: Preset,
  encoders: Preset[], override?: WorkflowOutputOverride, canceled = () => false): Promise<string[]> {
  if (!mediaFilter(kind)(file)) throw new Error(`该节点不支持此素材：${file}`);
  const params = preset.params;
  const output = applyOutputOverride({ ...toOutputSettings(normalizeOutputForm(params), preset.name), uniqueName: true }, override);
  const check = () => { if (canceled()) throw new Error('任务已取消'); };
  if (kind === 'upscale') {
    const status = await upscaleStatus();
    const media = isImagePath(file) ? 'image' : 'video';
    const id = params[media + 'Model'] || resolveUpscaleModelSelection(status.models, media, '', false);
    const model = status.models.find(m => m.kind === media && m.id === id);
    const scale = params[media + 'Scale'] ?? 2;
    if (!model?.compatible || !model.installed) throw new Error(model?.reason || `超分模型不可用：${id}`);
    if (!(model.scales ?? [2]).includes(scale)) throw new Error(`${model.label} 不支持 ${scale}×`);
    check();
    return [await upscaleRun({ model: id, imageOptions: params, scale, input: file, output, autoText: !!params.autoText, rect: Array.isArray(params.textRect) ? params.textRect : [] })];
  }
  if (kind === 'alpha' || kind === 'matting') {
    const matting = kind === 'matting';
    const status = matting ? await mattingStatus() : null;
    const caps = status?.formats?.output?.video ?? await getAlphaCapabilities();
    check();
    const resolve = (key: string, direction: 'compose' | 'decompose') => {
      const enc = resolveAlphaEncodingSelection(key, direction, caps, encoders);
      if (key.startsWith('preset:') && !enc.presetPayload) throw new Error(`引用的编码预设不可用：${key.slice(7)}`);
      return enc;
    };
    const mode = matting ? (isImagePath(file) ? 'transparent' : params.videoMode ?? 'transparent')
      : params.direction === 'decompose' ? params.decomposeMode ?? 'split' : 'transparent';
    const transparent = mode === 'transparent';
    const key = matting && isImagePath(file) ? 'fmt:prores4444' : transparent ? (matting ? params.transparentEncoding : params.composeEncoding)
      : (matting ? params.opaqueEncoding : params.decomposeEncoding);
    const enc = resolve(key || (transparent ? 'fmt:prores4444' : 'fmt:h264'), transparent ? 'compose' : 'decompose');
    const maskKey = matting ? params.maskEncoding : params.decomposeMaskEncoding;
    const mask = mode === 'split' && maskKey && maskKey !== 'follow' ? resolve(maskKey, 'decompose') : null;
    const options = {
      mode, format: enc.formatId, preset: enc.presetPayload,
      layout: mode === 'stack' ? (matting ? params.stackLayout : params.decomposeLayout) || 'alpha_top' : undefined,
      background: (matting ? params.background : params.decomposeBackground) || 'black',
      audio: mode === 'stack' ? (matting ? params.stackAudio : params.decomposeStackAudio) || 'keep'
        : (matting ? params.splitAudio : params.decomposeSplitAudio) || 'rgb',
      range: coerceAlphaRange((matting ? params.stackRange : params.decomposeRange) || 'tv', enc.effectiveFormat),
      maskFormat: mask?.formatId, maskPreset: mask?.presetPayload,
    };
    if (!matting) {
      if (!transparent) return decomposeAlphaVideo({ input: file, outputOptions: output, options });
      return [await composeAlphaVideo({ input: file, outputOptions: output, layout: params.composeLayout || 'rgb_top',
        fps: params.fpsOriginal === false ? params.fps ?? 25 : null, format: enc.formatId, preset: enc.presetPayload })];
    }
    const model = params.modelId || 'rvm_resnet50';
    const meta = MATTING_MODEL_META[model];
    if (!status?.models.some(m => m.id === model && m.ready)) throw new Error(`请先安装抠图模型：${model}`);
    const [item] = await mattingRun({ inputs: [file], model, outputOptions: output, options: {
      device: params.device ?? 'auto', deviceId: params.device !== 'cpu' && params.adapterId >= 0 ? params.adapterId : null,
      downsampleRatio: meta?.supportsDownsample && params.downsampleChoice !== 'auto' ? Number(params.downsampleChoice) || undefined : undefined,
      temporal: !!meta?.supportsTemporal && params.temporal !== false, mode, mask: isImagePath(file) && !!params.imageSaveMask,
      format: enc.formatId, preset: enc.presetPayload, alphaOptions: transparent ? undefined : options,
    } });
    if (!item || item.error || !item.outputs.length) throw new Error(item?.error || '未返回抠图结果');
    return item.outputs;
  }
  const full = kind === 'sequence' && params.fullDuration === true;
  const start = full ? 0 : params.startSeconds ?? 0;
  const end = params.fixedDur ? start + params.fixedVal : params.endSeconds;
  if (!Number.isFinite(start) || start < 0 || (kind !== 'screenshot' && !full && (!Number.isFinite(end) || end <= start))) {
    throw new Error('请在预设中设置 startSeconds 及有效的 endSeconds 或固定时长');
  }
  const cropFields = [params.cropX, params.cropY, params.cropWidth, params.cropHeight];
  const crop = cropFields.every(v => v === undefined) ? null : {
    x: params.cropX, y: params.cropY, w: params.cropWidth, h: params.cropHeight,
  };
  if (crop && (!cropFields.every(Number.isSafeInteger) || crop.x < 0 || crop.y < 0 || crop.w < 1 || crop.h < 1)) {
    throw new Error('裁剪需要完整的像素坐标与尺寸');
  }
  const encode = encoders.find(p => p.id === params.clipPresetId)?.params ?? {};
  if (kind === 'segment' && !encoders.some(p => p.id === params.clipPresetId)) throw new Error('请选择截取使用的转码预设');
  const info = await getVideoInfo(file);
  check();
  if (start >= info.duration || (kind !== 'screenshot' && !full && end > info.duration + 0.001) ||
      (crop && (crop.x + crop.w > info.width || crop.y + crop.h > info.height))) throw new Error('时间或裁剪区域超出素材范围');
  const w = params.w ?? DEFAULT_EXPORT_DIMENSIONS.width, h = params.h ?? DEFAULT_EXPORT_DIMENSIONS.height;
  const fps = params.fps ?? 25, quality = params.quality ?? 75;
  let path: string;
  switch (kind) {
    case 'screenshot': path = await screenshotFrame(file, start, w, h, params.imageFormat ?? 'png', quality, params.pngCompression ?? 6, crop, output); break;
    case 'gif': path = await exportGif(file, start, end-start, fps, w, h, params.gifCompression ?? 'optimized', crop, output); break;
    case 'webp': path = await exportWebp(file, start, end-start, fps, w, h, quality, crop, output); break;
    case 'sequence': path = await exportImageSequence(file, start, full ? info.duration : end-start, fps, w, h, params.imageFormat ?? 'jpg', quality, params.pngCompression ?? 6, crop, output); break;
    case 'segment': path = await exportSegment(file, start, end-start, fps, w, h, encode.container || 'mp4', crop, output, encode.videoCodec, encode.videoProfile, encode.crf, encode.videoBitrate, encode.pixelFormat, encode.audioCodec, encode.audioBitrate); break;
  }
  return [path];
}
