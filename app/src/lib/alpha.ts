// 双向透明通道能力查询、编码/转码预设匹配与命令封装（Wave 1B）
import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime, type OutputSettings } from './ffmpeg';

export type AlphaDirection = 'compose' | 'decompose';
export type AlphaLayout = 'rgb_top' | 'alpha_top' | 'rgb_left' | 'alpha_left';
export type AlphaDecomposeMode = 'split' | 'stack';
export type AlphaBackground = 'black' | 'white' | 'original';
export type AlphaAudioPolicy = 'rgb' | 'both' | 'keep' | 'mute';
export type AlphaRange = 'tv' | 'pc';

export interface AlphaFormatCapability {
  id: string;
  label: string;
  container: string;
  videoCodec: string;
  pixelFormat: string;
  profile: string;
  ranges?: AlphaRange[];
}

export interface AlphaCapabilities {
  compose: AlphaFormatCapability[];
  decompose: AlphaFormatCapability[];
}

export interface AlphaPresetPayload {
  videoCodec?: string;
  videoProfile?: string;
  container?: string;
  crf?: number;
  speedPreset?: string;
  tune?: string;
  videoLevel?: string;
  rateMode?: string;
  videoBitrate?: number;
  maxrate?: number;
  bufsize?: number;
  twoPass?: boolean;
  audioOnly?: boolean;
  noAudio?: boolean;
  audioCodec?: string;
  audioBitrate?: number;
}

export interface AlphaDecomposeOptions {
  mode: AlphaDecomposeMode;
  layout?: AlphaLayout;
  background: AlphaBackground;
  audio?: AlphaAudioPolicy;
  range: AlphaRange;
  format?: string;
  preset?: AlphaPresetPayload;
  maskFormat?: string;
  maskPreset?: AlphaPresetPayload;
}

export interface AlphaComposeRequest {
  input: string;
  fps: number | null;
  outputOptions: OutputSettings;
  layout?: AlphaLayout;
  format?: string;
  preset?: AlphaPresetPayload;
}

export interface AlphaDecomposeRequest {
  input: string;
  options: AlphaDecomposeOptions;
  outputOptions: OutputSettings;
}

export interface EncodePresetLike {
  id: string;
  name: string;
  params: Record<string, any>;
}

export const DEFAULT_ALPHA_CAPABILITIES: AlphaCapabilities = {
  compose: [
    {
      id: 'prores4444',
      label: 'MOV · ProRes 4444',
      container: 'mov',
      videoCodec: 'prores_ks',
      pixelFormat: 'yuva444p10le',
      profile: '4',
    },
    {
      id: 'vp9_alpha',
      label: 'WebM · VP9 Alpha',
      container: 'webm',
      videoCodec: 'libvpx-vp9',
      pixelFormat: 'yuva420p',
      profile: '',
    },
    {
      id: 'png_alpha',
      label: 'MOV · PNG Alpha',
      container: 'mov',
      videoCodec: 'png',
      pixelFormat: 'rgba',
      profile: '',
    },
    {
      id: 'qtrle',
      label: 'MOV · Animation Alpha',
      container: 'mov',
      videoCodec: 'qtrle',
      pixelFormat: 'argb',
      profile: '',
    },
    {
      id: 'ffv1_alpha',
      label: 'MKV · FFV1 Alpha',
      container: 'mkv',
      videoCodec: 'ffv1',
      pixelFormat: 'bgra',
      profile: '',
    },
  ],
  decompose: [
    {
      id: 'h264',
      label: 'MP4 · H.264',
      container: 'mp4',
      videoCodec: 'libx264',
      pixelFormat: 'yuv420p',
      profile: '',
      ranges: ['tv', 'pc'],
    },
    {
      id: 'h265',
      label: 'MP4 · H.265',
      container: 'mp4',
      videoCodec: 'libx265',
      pixelFormat: 'yuv420p',
      profile: '',
      ranges: ['tv', 'pc'],
    },
    {
      id: 'prores422hq',
      label: 'MOV · ProRes 422 HQ',
      container: 'mov',
      videoCodec: 'prores_ks',
      pixelFormat: 'yuv422p10le',
      profile: '3',
      ranges: ['tv'],
    },
    {
      id: 'ffv1',
      label: 'MKV · FFV1',
      container: 'mkv',
      videoCodec: 'ffv1',
      pixelFormat: 'yuv420p',
      profile: '',
      ranges: ['tv', 'pc'],
    },
    {
      id: 'vp9',
      label: 'WebM · VP9',
      container: 'webm',
      videoCodec: 'libvpx-vp9',
      pixelFormat: 'yuv420p',
      profile: '',
      ranges: ['tv', 'pc'],
    },
  ],
};

export const ALPHA_LAYOUT_OPTIONS: readonly {
  value: AlphaLayout;
  label: string;
  shortLabel: string;
  orientation: 'vertical' | 'horizontal';
  alphaFirst: boolean;
}[] = [
  { value: 'alpha_top', label: '上 Alpha · 下 RGB', shortLabel: '上 A / 下 RGB', orientation: 'vertical', alphaFirst: true },
  { value: 'rgb_top', label: '上 RGB · 下 Alpha', shortLabel: '上 RGB / 下 A', orientation: 'vertical', alphaFirst: false },
  { value: 'alpha_left', label: '左 Alpha · 右 RGB', shortLabel: '左 A / 右 RGB', orientation: 'horizontal', alphaFirst: true },
  { value: 'rgb_left', label: '左 RGB · 右 Alpha', shortLabel: '左 RGB / 右 A', orientation: 'horizontal', alphaFirst: false },
];

export const COMPOSE_LAYOUT_OPTIONS: readonly {
  value: AlphaLayout;
  label: string;
  shortLabel: string;
  orientation: 'vertical' | 'horizontal';
  alphaFirst: boolean;
}[] = [
  ALPHA_LAYOUT_OPTIONS[1],
  ALPHA_LAYOUT_OPTIONS[0],
  ALPHA_LAYOUT_OPTIONS[3],
  ALPHA_LAYOUT_OPTIONS[2],
];

export const ALPHA_BACKGROUND_OPTIONS: readonly { value: AlphaBackground; label: string; hint: string }[] = [
  { value: 'black', label: '纯黑底', hint: '清除透明区杂色（推荐）' },
  { value: 'white', label: '纯白底', hint: '适合浅色背景审看' },
  { value: 'original', label: '直通原 RGB', hint: '保留未合成的 Straight RGB' },
];

export function formatSelectionKey(formatId: string): string {
  return `fmt:${formatId}`;
}

export function presetSelectionKey(presetId: string): string {
  return `preset:${presetId}`;
}

export function toAlphaPresetPayload(params: Record<string, any> | null | undefined): AlphaPresetPayload {
  const p = params ?? {};
  const payload: AlphaPresetPayload = {};
  if (typeof p.videoCodec === 'string') payload.videoCodec = p.videoCodec;
  if (typeof p.videoProfile === 'string') payload.videoProfile = p.videoProfile;
  if (typeof p.container === 'string') payload.container = p.container;
  if (typeof p.crf === 'number' && Number.isFinite(p.crf)) payload.crf = Math.round(p.crf);
  if (typeof p.speedPreset === 'string') payload.speedPreset = p.speedPreset;
  if (typeof p.tune === 'string') payload.tune = p.tune;
  if (typeof p.videoLevel === 'string') payload.videoLevel = p.videoLevel;
  if (typeof p.rateMode === 'string') payload.rateMode = p.rateMode;
  if (typeof p.videoBitrate === 'number' && Number.isFinite(p.videoBitrate)) payload.videoBitrate = Math.round(p.videoBitrate);
  if (typeof p.maxrate === 'number' && Number.isFinite(p.maxrate)) payload.maxrate = Math.round(p.maxrate);
  if (typeof p.bufsize === 'number' && Number.isFinite(p.bufsize)) payload.bufsize = Math.round(p.bufsize);
  if (typeof p.twoPass === 'boolean') payload.twoPass = p.twoPass;
  if (typeof p.audioOnly === 'boolean') payload.audioOnly = p.audioOnly;
  if (typeof p.noAudio === 'boolean') payload.noAudio = p.noAudio;
  if (typeof p.audioCodec === 'string') payload.audioCodec = p.audioCodec;
  if (typeof p.audioBitrate === 'number' && Number.isFinite(p.audioBitrate)) payload.audioBitrate = Math.round(p.audioBitrate);
  return payload;
}

export function matchEncodePresetToAlphaFormat(
  params: Record<string, any> | null | undefined,
  kind: AlphaDirection,
  capabilities: AlphaCapabilities = DEFAULT_ALPHA_CAPABILITIES,
): { compatible: true; format: AlphaFormatCapability } | { compatible: false; reason: string } {
  const p = toAlphaPresetPayload(params);
  if (p.twoPass || p.audioOnly || p.rateMode === 'filesize') {
    return { compatible: false, reason: '不支持两遍编码、目标体积或纯音频预设' };
  }
  const list = kind === 'compose' ? capabilities.compose : capabilities.decompose;
  const rawCodec = p.videoCodec ?? '';
  const codec = rawCodec === 'prores' ? 'prores_ks' : rawCodec;
  const container = p.container ?? '';
  let selected = list[0];
  if (codec) {
    const found = list.find((f) => f.videoCodec === codec && (!container || f.container === container));
    if (!found) {
      return { compatible: false, reason: '该转码预设的容器或编码器不支持此透明通道模式' };
    }
    selected = found;
  } else if (container) {
    const found = list.find((f) => f.container === container);
    if (!found) {
      return { compatible: false, reason: '该转码预设的容器不支持此透明通道模式' };
    }
    selected = found;
  }
  if (selected.videoCodec === 'prores_ks' && p.videoProfile) {
    const profile = p.videoProfile;
    const valid = kind === 'compose'
      ? profile === '4444' || profile === '4' || profile === '4444xq' || profile === '5'
      : profile === '422hq' || profile === 'hq' || profile === '3';
    if (!valid) {
      return {
        compatible: false,
        reason: kind === 'compose' ? '透明输出仅兼容 ProRes 4444 / 4444 XQ' : '不透明拆解仅兼容 ProRes 422 HQ',
      };
    }
  }
  return { compatible: true, format: selected };
}

export interface ResolvedAlphaEncoding {
  selectionKey: string;
  formatId?: string;
  presetPayload?: AlphaPresetPayload;
  presetName?: string;
  effectiveFormat: AlphaFormatCapability;
  supportsFullRange: boolean;
}

export function supportsFullRange(format: AlphaFormatCapability | null | undefined): boolean {
  if (!format) return true;
  if (Array.isArray(format.ranges)) {
    return format.ranges.includes('pc');
  }
  return format.id !== 'prores422hq';
}

export function coerceAlphaRange(
  range: AlphaRange,
  format: AlphaFormatCapability | null | undefined,
): AlphaRange {
  return supportsFullRange(format) ? range : 'tv';
}

export function resolveAlphaEncodingSelection(
  selectionKey: string,
  kind: AlphaDirection,
  capabilities: AlphaCapabilities,
  encodePresets: readonly EncodePresetLike[],
): ResolvedAlphaEncoding {
  const list = kind === 'compose' ? capabilities.compose : capabilities.decompose;
  const fallback = list[0] ?? (kind === 'compose' ? DEFAULT_ALPHA_CAPABILITIES.compose[0] : DEFAULT_ALPHA_CAPABILITIES.decompose[0]);

  if (selectionKey.startsWith('preset:')) {
    const presetId = selectionKey.slice('preset:'.length);
    const preset = encodePresets.find((item) => item.id === presetId);
    if (preset) {
      const matched = matchEncodePresetToAlphaFormat(preset.params, kind, capabilities);
      if (matched.compatible) {
        return {
          selectionKey,
          formatId: undefined,
          presetPayload: toAlphaPresetPayload(preset.params),
          presetName: preset.name,
          effectiveFormat: matched.format,
          supportsFullRange: supportsFullRange(matched.format),
        };
      }
    }
  }

  const rawFormatId = selectionKey.startsWith('fmt:') ? selectionKey.slice('fmt:'.length) : selectionKey;
  const format = list.find((item) => item.id === rawFormatId) ?? fallback;
  return {
    selectionKey: formatSelectionKey(format.id),
    formatId: format.id,
    presetPayload: undefined,
    effectiveFormat: format,
    supportsFullRange: supportsFullRange(format),
  };
}

export function computeAlphaOutputDimensions(
  width: number,
  height: number,
  direction: AlphaDirection,
  mode: AlphaDecomposeMode,
  layout: AlphaLayout,
): { width: number; height: number } | null {
  if (width <= 0 || height <= 0) return null;
  const vertical = layout === 'rgb_top' || layout === 'alpha_top';
  if (direction === 'compose') {
    if (vertical) {
      if (height % 2 !== 0) return null;
      return { width, height: height / 2 };
    }
    if (width % 2 !== 0) return null;
    return { width: width / 2, height };
  }
  const evenW = Math.ceil(width / 2) * 2;
  const evenH = Math.ceil(height / 2) * 2;
  if (mode === 'split') {
    return { width: evenW, height: evenH };
  }
  return vertical
    ? { width: evenW, height: evenH * 2 }
    : { width: evenW * 2, height: evenH };
}

export function getAlphaCapabilities(): Promise<AlphaCapabilities> {
  if (!isTauriRuntime()) {
    return Promise.resolve(DEFAULT_ALPHA_CAPABILITIES);
  }
  return invoke<AlphaCapabilities>('alpha_capabilities').catch(() => DEFAULT_ALPHA_CAPABILITIES);
}

export function composeAlphaVideo(req: AlphaComposeRequest): Promise<string> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('透明通道合成仅在桌面端运行，当前为浏览器预览模式'));
  }
  return invoke<string>('compose_alpha', {
    input: req.input,
    fps: req.fps,
    outputOptions: req.outputOptions,
    layout: req.layout ?? 'rgb_top',
    format: req.format ?? null,
    preset: req.preset ?? null,
  });
}

export function decomposeAlphaVideo(req: AlphaDecomposeRequest): Promise<string[]> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('透明通道拆解仅在桌面端运行，当前为浏览器预览模式'));
  }
  return invoke<string[]>('decompose_alpha', {
    input: req.input,
    options: req.options,
    outputOptions: req.outputOptions,
  });
}
