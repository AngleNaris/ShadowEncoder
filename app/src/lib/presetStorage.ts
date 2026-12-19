export const PRESET_TYPES = [
  'encode', 'mix', 'check', 'alpha', 'upscale', 'matting', 'screenshot', 'segment', 'gif', 'webp', 'sequence', 'backup', 'workflow',
] as const;

export type PresetType = typeof PRESET_TYPES[number];

export interface Preset {
  id: string;
  name: string;
  type: PresetType;
  params: Record<string, any>;
  revision?: number;
}

export type PresetStore = Record<PresetType, Preset[]>;

export const PRESET_STORAGE_VERSION = 2;
export const PRESET_STORAGE_KEY = 'shadowencoder.presets.v2';
export const LEGACY_PRESET_STORAGE_KEY = 'shadowencoder.presets.v1';

const LEGACY_BUILT_IN_PRESET_IDS = new Set([
  'enc-default-1',
  'enc-default-2',
  'mix-default-1',
  'check-default-1',
  'alpha-default-1',
  'shot-default-1',
  'seg-default-1',
  'gif-default-1',
  'webp-default-1',
  'backup-default-1',
  'workflow-default-1',
]);

type StoredPresetPayload = {
  version?: number;
  presets?: Partial<Record<PresetType, unknown>>;
};

type PresetStorageReader = {
  getItem: (key: string) => string | null;
};

export function createPresetId(): string {
  return globalThis.crypto?.randomUUID?.()
    ?? `p_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

export function clonePresets(list: Preset[]): Preset[] {
  return list.map((preset) => ({
    ...preset,
    revision: Math.max(1, Math.trunc(Number(preset.revision) || 1)),
    params: JSON.parse(JSON.stringify(preset.params || {})),
  }));
}

export function emptyPresetStore(): PresetStore {
  return {
    encode: [],
    mix: [],
    check: [],
    alpha: [],
    upscale: [],
    matting: [],
    screenshot: [],
    segment: [],
    gif: [],
    webp: [],
    sequence: [],
    backup: [],
    workflow: [],
  };
}

function decodePresetStore(
  serialized: string | null,
  expectedVersion: number,
  removeLegacyBuiltIns: boolean,
): PresetStore | null {
  if (!serialized) return null;
  try {
    const parsed = JSON.parse(serialized) as StoredPresetPayload;
    if (parsed.version !== expectedVersion || !parsed.presets || typeof parsed.presets !== 'object') {
      return null;
    }
    const result = emptyPresetStore();
    for (const type of PRESET_TYPES) {
      const list = parsed.presets[type];
      if (!Array.isArray(list)) continue;
      result[type] = clonePresets(list
        .filter((item): item is Preset => Boolean(item && typeof item === 'object'))
        .map((item) => ({
          id: String(item.id || createPresetId()),
          name: String(item.name || '未命名预设'),
          type,
          params: item.params && typeof item.params === 'object' ? item.params : {},
          revision: item.revision,
        }))
        .filter((preset) => !removeLegacyBuiltIns || !LEGACY_BUILT_IN_PRESET_IDS.has(preset.id)));
    }
    return result;
  } catch {
    return null;
  }
}

export function loadPresetStore(storage?: PresetStorageReader | null): PresetStore {
  if (!storage) return emptyPresetStore();
  const current = decodePresetStore(
    storage.getItem(PRESET_STORAGE_KEY),
    PRESET_STORAGE_VERSION,
    false,
  );
  if (current) return current;

  return decodePresetStore(storage.getItem(LEGACY_PRESET_STORAGE_KEY), 1, true)
    ?? emptyPresetStore();
}

export function serializePresetStore(presets: PresetStore): string {
  return JSON.stringify({ version: PRESET_STORAGE_VERSION, presets });
}

// 1.0 的 defaults/custom 是扁平编码参数，audioOnly 在这份格式中表示去掉音轨。
function legacyEncodePreset(item: Record<string, unknown>) {
  const { id, name, scale, audioOnly, audioBitrate, unsharp, denoise, ...params } = item;
  const edge = Number(scale);
  const bitrate = Number(String(audioBitrate ?? 0).replace(/k$/i, ''));
  const strength = String(unsharp ?? 0).split(':');
  const sharp = Number(strength[2] ?? strength[0]);
  const noise = denoise == null || denoise === 'none' ? 0 : Number(denoise);
  if (!params.videoCodec || ![edge, bitrate, sharp, noise].every(Number.isFinite)) {
    throw new Error('旧版转码预设的编码参数无效');
  }
  return {
    id, name, type: 'encode',
    params: {
      ...params, outputKind: 'video', noAudio: audioOnly === true,
      scaleMode: edge > 0 ? 'longEdge' : 'original', scaleEdge: edge, keepRes: edge <= 0,
      audioBitrate: bitrate, unsharp: sharp, denoise: noise,
    },
  };
}

export function parsePresetImport(text: string, type: PresetType, existing: Preset[] = []): Preset[] {
  let data;
  try {
    data = JSON.parse(text.replace(/^\uFEFF/, ''));
  } catch {
    throw new Error('JSON 语法错误，请检查文件内容');
  }
  const legacy = data?.version === '1.0' && Array.isArray(data.defaults) && Array.isArray(data.custom);
  if ((legacy && type !== 'encode') || (data?.type && data.type !== type)) {
    throw new Error('预设类型不匹配，请切换到对应的功能页导入');
  }
  const list = legacy ? [...data.defaults, ...data.custom] : Array.isArray(data) ? data : data?.presets;
  if (!Array.isArray(list)) throw new Error('无法识别此预设文件格式');
  if (!list.length) throw new Error('文件中没有预设');
  const ids = new Map(existing.map(p => [p.id, p]));
  return list.flatMap((item, index) => {
    const entry = legacy && item ? legacyEncodePreset(item) : item;
    if (entry?.type && entry.type !== type) throw new Error(`第 ${index + 1} 条预设类型不匹配`);
    if (!entry?.params || typeof entry.params !== 'object' || Array.isArray(entry.params)) {
      throw new Error(`第 ${index + 1} 条预设参数无效`);
    }
    const name = String(entry.name ?? '').trim() || '导入预设';
    let id = String(entry.id ?? '').trim() || createPresetId();
    const revision = Math.max(1, Math.trunc(Number(entry.revision) || 1));
    // 1.0 custom entries sometimes reused a default ID and had no workflow references.
    if (legacy && ids.has(id) && !existing.some(p => p.id === id)) id = createPresetId();
    const prior = ids.get(id);
    if (prior) {
      if (prior.type === type && prior.name === name && (prior.revision ?? 1) === revision
          && JSON.stringify(prior.params) === JSON.stringify(entry.params)) return [];
      throw new Error('预设 ID 与已有内容冲突，未导入。请先备份并核对同 ID 的预设。');
    }
    const preset = { id, name, type, params: entry.params, revision };
    ids.set(id, preset);
    return [preset];
  });
}
