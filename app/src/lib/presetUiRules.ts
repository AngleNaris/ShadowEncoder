export type SharedPresetUiType =
  | 'mix'
  | 'check'
  | 'alpha'
  | 'upscale'
  | 'matting'
  | 'screenshot'
  | 'segment'
  | 'gif'
  | 'webp'
  | 'sequence';

type FieldState = Record<string, unknown>;

const RATIO_TYPES = new Set<SharedPresetUiType>(['screenshot', 'segment', 'gif', 'webp', 'sequence']);

export function isPresetUiFieldVisible(
  type: SharedPresetUiType,
  key: string,
  state: FieldState,
): boolean {
  if (type === 'check' && state.qualityMode === 'scan') return !['fpsTol', 'blackDetect', 'refEncPresetId'].includes(key);
  if (type === 'upscale') {
    if (key === 'kandinskyCreativity') return state.imageModel === 'kandinsky_imagesr_2';
    if (key.startsWith('seed')) return state.imageModel === 'seedvr2';
    if (key === 'hypirPrompt') return state.imageModel === 'hypir';
  }
  if (type === 'alpha') {
    if (key.startsWith('compose')) return state.direction !== 'decompose';
    if (key.startsWith('decompose')) {
      if (state.direction !== 'decompose') return false;
      if (['decomposeLayout', 'decomposeStackAudio', 'decomposeRange'].includes(key)) return state.decomposeMode === 'stack';
      if (['decomposeMaskEncoding', 'decomposeSplitAudio'].includes(key)) return state.decomposeMode !== 'stack';
    }
  }
  if (type === 'matting') {
    if (key === 'adapterId') return state.device === 'directml';
    if (key === 'transparentEncoding') return state.videoMode === 'transparent';
    if (key === 'opaqueEncoding' || key === 'background') return state.videoMode !== 'transparent';
    if (key === 'maskEncoding' || key === 'splitAudio') return state.videoMode === 'split';
    if (key.startsWith('stack')) return state.videoMode === 'stack';
  }
  if (RATIO_TYPES.has(type) && (key === 'startSeconds' || key === 'endSeconds')) {
    return !(type === 'sequence' && state.fullDuration) && !(key === 'endSeconds' && state.fixedDur);
  }
  if (RATIO_TYPES.has(type) && key === 'customRatio') {
    return state.aspect === 'custom';
  }
  if ((type === 'screenshot' || type === 'sequence') && key === 'quality') {
    return state.imageFormat === 'jpg' || state.imageFormat === 'webp';
  }
  if ((type === 'screenshot' || type === 'sequence') && key === 'pngCompression') {
    return state.imageFormat === 'png';
  }
  if (type === 'segment' && key === 'fps') {
    return false;
  }
  return true;
}

export function isPresetUiFieldDisabled(
  type: SharedPresetUiType,
  key: string,
  state: FieldState,
): boolean {
  if (type === 'mix' && ['lnI', 'lnTp', 'lnLra'].includes(key)) {
    return state.lnOn !== true;
  }
  if (type === 'mix' && ['cpTh', 'cpGain'].includes(key)) {
    return state.tpOn !== true;
  }
  if (type === 'check' && key === 'fpsTol') {
    return !String(state.refEncPresetId ?? '').trim();
  }
  if (type === 'alpha' && key === 'fps') {
    return state.fpsOriginal !== false;
  }
  if (RATIO_TYPES.has(type) && (key === 'w' || key === 'h')) {
    return state.aspect === 'free' || state.aspect === 'match';
  }
  if ((type === 'segment' || type === 'gif' || type === 'webp' || type === 'sequence') && key === 'fixedVal') {
    return state.fixedDur !== true || (type === 'sequence' && state.fullDuration === true);
  }
  return false;
}
