// 本地 ONNX Runtime + DirectML 抠图 Tauri 命令封装与模型三档元数据（Wave 2A/2B）
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type { UnlistenFn } from '@tauri-apps/api/event';
import {
  DEFAULT_ALPHA_CAPABILITIES,
  type AlphaCapabilities,
  type AlphaDecomposeOptions,
  type AlphaLayout,
  type AlphaPresetPayload,
} from './alpha';
import { isTauriRuntime, type OutputSettings } from './ffmpeg';
import { mediaExtension } from './mediaExtensions';

export type MattingDevice = 'auto' | 'directml' | 'cpu';
export type MattingVideoMode = 'transparent' | 'split' | 'stack';
export type MattingTierId = 'portrait_video' | 'general' | 'fine_edges';

export interface MattingModelEntry {
  id: string;
  name: string;
  usage: string[];
  license: string;
  bytes: number;
  revision: string;
  url: string;
  sha256: string | null;
  integrity: string;
  ready: boolean;
  localPath: string;
  cpuFallback?: MattingModelEntry;
}

export interface MattingAdapter {
  id: number;
  name: string;
  dedicatedBytes: number;
}

export interface MattingSupportedFormats {
  input: {
    image: string[];
    video: string[];
  };
  output: {
    image: string[];
    video: AlphaCapabilities;
  };
  videoModes: MattingVideoMode[];
  layouts: AlphaLayout[];
}

export interface MattingStatus {
  directmlAvailable: boolean;
  gpu: string | null;
  adapters: MattingAdapter[];
  cpuFallback: boolean;
  runtimePath: string | null;
  reason: string | null;
  modelDir: string;
  models: MattingModelEntry[];
  formats: MattingSupportedFormats;
}

export interface MattingMetrics {
  backend: string;
  dmlNodes: number;
  cpuNodes: number;
  firstInferenceMs: number;
  meanInferenceMs: number;
  meanWarmInferenceMs: number | null;
  meanFrameMs: number;
  frames: number;
  adapter: string | null;
  deviceId: number | null;
  fallbackReason?: string | null;
}

export interface MattingPreviewOptions {
  device?: MattingDevice;
  deviceId?: number | null;
  downsampleRatio?: number | null;
  temporal?: boolean;
  mask?: boolean;
}

export interface MattingPreviewResult {
  rgbaPng: string;
  maskPng?: string | null;
  width: number;
  height: number;
  timeSec: number;
  metrics: MattingMetrics;
}

export interface MattingRunOptions {
  device?: MattingDevice;
  deviceId?: number | null;
  downsampleRatio?: number | null;
  temporal?: boolean;
  mode?: MattingVideoMode;
  mask?: boolean;
  format?: string;
  preset?: AlphaPresetPayload;
  alphaOptions?: Partial<AlphaDecomposeOptions>;
}

export interface MattingRunItem {
  sourcePath: string;
  outputs: string[];
  error?: string | null;
  metrics?: MattingMetrics | null;
  elapsedMs: number;
}

export interface MattingProgressEvent {
  model: string;
  phase: 'download' | 'inference' | 'complete' | string;
  sourcePath?: string | null;
  completed: number;
  total?: number | null;
  percent?: number | null;
}

export interface MattingModelPresentation {
  id: string;
  tier: MattingTierId;
  tierLabel: string;
  title: string;
  summary: string;
  supportsTemporal: boolean;
  supportsDownsample: boolean;
  recommendedFor: 'video' | 'both' | 'fine';
}

export const MATTING_MODEL_META: Record<string, MattingModelPresentation> = {
  rvm_resnet50: {
    id: 'rvm_resnet50',
    tier: 'portrait_video',
    tierLabel: '人像视频主力',
    title: 'RVM ResNet50',
    summary: '人像视频首选，自带帧间连贯优化，边缘稳定不闪烁',
    supportsTemporal: false,
    supportsDownsample: true,
    recommendedFor: 'video',
  },
  rvm_mobilenetv3: {
    id: 'rvm_mobilenetv3',
    tier: 'portrait_video',
    tierLabel: '人像视频主力',
    title: 'RVM MobileNetV3',
    summary: '极速轻量人像视频模型（~14 MB），高帧率批处理省显存',
    supportsTemporal: false,
    supportsDownsample: true,
    recommendedFor: 'video',
  },
  ben2_base: {
    id: 'ben2_base',
    tier: 'general',
    tierLabel: '通用主体（图/视频）',
    title: 'BEN2 Base',
    summary: '静态图片与任意主体（商品 / 插画 / 动物 / 道具）通用抠图',
    supportsTemporal: true,
    supportsDownsample: false,
    recommendedFor: 'both',
  },
  birefnet_matting: {
    id: 'birefnet_matting',
    tier: 'fine_edges',
    tierLabel: '半透明高精选装',
    title: 'BiRefNet Matting',
    summary: '发丝、婚纱、烟雾与半透明玻璃等精细 Alpha 边缘选装',
    supportsTemporal: true,
    supportsDownsample: false,
    recommendedFor: 'fine',
  },
};

export const MATTING_IMAGE_EXTENSIONS = new Set([
  'png', 'jpg', 'jpeg', 'webp', 'bmp', 'tif', 'tiff',
]);

export const MATTING_VIDEO_EXTENSIONS = new Set([
  'mp4', 'mov', 'mkv', 'webm', 'm4v', 'avi', 'mxf', 'mts', 'm2ts', 'ts',
]);

export function isMattingImagePath(path: string): boolean {
  return MATTING_IMAGE_EXTENSIONS.has(mediaExtension(path));
}

export function isMattingVideoPath(path: string): boolean {
  return MATTING_VIDEO_EXTENSIONS.has(mediaExtension(path));
}

export function isMattingSupportedPath(path: string): boolean {
  return isMattingImagePath(path) || isMattingVideoPath(path);
}

export function formatMattingBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const mb = bytes / (1024 * 1024);
  if (mb >= 1024) return `${(mb / 1024).toFixed(2)} GB`;
  if (mb >= 10) return `${mb.toFixed(0)} MB`;
  return `${mb.toFixed(1)} MB`;
}

export function resolveMattingModelSelection(
  models: readonly MattingModelEntry[],
  currentId: string,
  preferCurrent: boolean,
  activePath: string | null,
): string {
  if (preferCurrent && currentId && models.some((m) => m.id === currentId)) {
    return currentId;
  }
  const activeIsImage = Boolean(activePath && isMattingImagePath(activePath));
  const preferredOrder = activeIsImage
    ? ['ben2_base', 'birefnet_matting', 'rvm_resnet50', 'rvm_mobilenetv3']
    : ['rvm_resnet50', 'rvm_mobilenetv3', 'ben2_base', 'birefnet_matting'];

  for (const id of preferredOrder) {
    const readyMatch = models.find((m) => m.id === id && m.ready);
    if (readyMatch) return readyMatch.id;
  }
  for (const id of preferredOrder) {
    const found = models.find((m) => m.id === id);
    if (found) return found.id;
  }
  return models[0]?.id ?? '';
}

export function formatMattingMetricsSummary(
  metrics: MattingMetrics | null | undefined,
  options?: { includeAdapter?: boolean; includeNodes?: boolean },
): string {
  if (!metrics) return '';
  const includeAdapter = options?.includeAdapter ?? true;
  const includeNodes = options?.includeNodes ?? true;
  const totalNodes = metrics.dmlNodes + metrics.cpuNodes;
  const backendLabel = metrics.backend === 'directml'
    ? (metrics.cpuNodes > 0 && metrics.dmlNodes > 0 ? 'DirectML + CPU 混合' : 'DirectML GPU')
    : metrics.backend === 'mixed'
      ? 'DirectML + CPU 混合'
      : metrics.backend === 'cpu'
        ? 'CPU 推理'
        : metrics.backend;
  const parts: string[] = [backendLabel];
  if (includeAdapter && metrics.adapter) parts.push(metrics.adapter);
  const ms = metrics.meanWarmInferenceMs ?? metrics.meanInferenceMs;
  if (Number.isFinite(ms) && ms > 0) parts.push(`${ms.toFixed(1)} ms`);
  if (includeNodes && totalNodes > 0) parts.push(`DML ${metrics.dmlNodes}/${totalNodes}`);
  return parts.join(' · ');
}

export function formatMattingProgressDetail(
  event: MattingProgressEvent,
  modelLabel: string,
  fileName?: string,
): string {
  const pct = typeof event.percent === 'number' && Number.isFinite(event.percent)
    ? Math.max(0, Math.min(100, Math.round(event.percent)))
    : null;
  if (event.phase === 'download') {
    const done = formatMattingBytes(event.completed);
    const total = event.total ? formatMattingBytes(event.total) : '';
    const ratio = total ? `${done} / ${total}` : done;
    return pct !== null ? `下载 ${modelLabel} · ${pct}% (${ratio})` : `下载 ${modelLabel} · ${ratio}`;
  }
  if (event.phase === 'inference') {
    const framePart = event.total && event.total > 0
      ? `第 ${event.completed}/${event.total} 帧`
      : `已处理 ${event.completed} 帧`;
    const prefix = fileName ? `${fileName} · ` : '';
    return pct !== null ? `${prefix}${framePart} (${pct}%)` : `${prefix}${framePart}`;
  }
  if (event.phase === 'complete') {
    return fileName ? `${fileName} · 抠图完成` : `${modelLabel} 已就绪`;
  }
  return `${modelLabel} 处理中...`;
}

export const FALLBACK_MATTING_MODELS: MattingModelEntry[] = [
  {
    id: 'rvm_resnet50',
    name: 'RVM ResNet50',
    usage: ['portrait', 'video', 'recommended'],
    license: 'GPL-3.0',
    bytes: 107_479_165,
    revision: 'v1.0.0',
    url: '',
    sha256: null,
    integrity: 'official_asset_size_and_local_sha256',
    ready: false,
    localPath: '',
  },
  {
    id: 'rvm_mobilenetv3',
    name: 'RVM MobileNetV3',
    usage: ['portrait', 'video', 'lightweight'],
    license: 'GPL-3.0',
    bytes: 14_975_696,
    revision: 'v1.0.0',
    url: '',
    sha256: null,
    integrity: 'pinned_sha256',
    ready: false,
    localPath: '',
  },
  {
    id: 'ben2_base',
    name: 'BEN2 Base',
    usage: ['general', 'image', 'video', 'illustration'],
    license: 'MIT',
    bytes: 219_121_675,
    revision: 'c552aa82688edce09f0ac9d2e31ad53d9d629010',
    url: '',
    sha256: null,
    integrity: 'pinned_sha256',
    ready: false,
    localPath: '',
  },
  {
    id: 'birefnet_matting',
    name: 'BiRefNet Matting',
    usage: ['fine_edges', 'translucent', 'optional'],
    license: 'MIT',
    bytes: 940_840_787,
    revision: '0d58d809b3a360b44c556223d2f5812aeace9ba3',
    url: '',
    sha256: null,
    integrity: 'pinned_sha256',
    ready: false,
    localPath: '',
  },
];

export const DEFAULT_MATTING_FORMATS: MattingSupportedFormats = {
  input: {
    image: Array.from(MATTING_IMAGE_EXTENSIONS),
    video: Array.from(MATTING_VIDEO_EXTENSIONS),
  },
  output: {
    image: ['png'],
    video: DEFAULT_ALPHA_CAPABILITIES,
  },
  videoModes: ['transparent', 'split', 'stack'],
  layouts: ['rgb_top', 'alpha_top', 'rgb_left', 'alpha_left'],
};

export function mattingStatus(): Promise<MattingStatus> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('本地 DirectML 抠图仅在 Windows 桌面端运行，当前为浏览器预览模式'));
  }
  return invoke<MattingStatus>('matting_status');
}

export function mattingModels(): Promise<MattingModelEntry[]> {
  if (!isTauriRuntime()) {
    return Promise.resolve(FALLBACK_MATTING_MODELS);
  }
  return invoke<MattingModelEntry[]>('matting_models');
}

export function mattingDownload(model: string): Promise<MattingModelEntry> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('模型下载仅在 Windows 桌面端运行'));
  }
  return invoke<MattingModelEntry>('matting_download', { model });
}

export function mattingPreviewFrame(req: {
  input: string;
  timeSec?: number;
  model: string;
  options?: MattingPreviewOptions;
}): Promise<MattingPreviewResult> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('实时试抠预览仅在 Windows 桌面端运行'));
  }
  return invoke<MattingPreviewResult>('matting_preview_frame', {
    input: req.input,
    timeSec: req.timeSec ?? 0,
    model: req.model,
    options: req.options ?? {},
  });
}

export function mattingRun(req: {
  inputs: string[];
  model: string;
  options?: MattingRunOptions;
  outputOptions?: OutputSettings;
}): Promise<MattingRunItem[]> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('抠图任务仅在 Windows 桌面端运行'));
  }
  return invoke<MattingRunItem[]>('matting_run', {
    inputs: req.inputs,
    model: req.model,
    options: req.options ?? {},
    outputOptions: req.outputOptions ?? null,
  });
}

export function subscribeMattingProgress(cb: (event: MattingProgressEvent) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return Promise.resolve(() => {});
  return getCurrentWebview().listen<MattingProgressEvent>('matting-progress', (event) => cb(event.payload));
}
