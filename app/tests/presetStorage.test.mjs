import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import {
  LEGACY_PRESET_STORAGE_KEY,
  PRESET_STORAGE_KEY,
  PRESET_STORAGE_VERSION,
  PRESET_TYPES,
  emptyPresetStore,
  loadPresetStore,
  parsePresetImport,
  serializePresetStore,
} from '../src/lib/presetStorage.ts';

const legacyFile = readFileSync(new URL('../presets.json', import.meta.url), 'utf8');

test('导入 1.0 编码预设时保留视频，前三条静音，数值字段转换成当前单位', () => {
  const list = parsePresetImport(legacyFile, 'encode');
  assert.deepEqual(list.map(p => p.name), JSON.parse(legacyFile).defaults.map(p => p.name));
  assert.deepEqual(list.map(p => p.params.scaleEdge), [1280, 720, 1080, 1280, 1920, 2560, 3840]);
  assert.equal(new Set(list.map(p => p.id)).size, 7);
  list.forEach(({ type, params }, i) => {
    assert.equal(type, 'encode');
    assert.equal(params.outputKind, 'video');
    assert.equal(params.noAudio, i < 3);
    assert.equal(params.scaleMode, 'longEdge');
    assert.equal(params.audioBitrate, 320);
    assert.equal(params.unsharp, 0.8);
    assert.equal(params.denoise, 0);
    assert.ok(!('audioOnly' in params));
  });
  const legacy = JSON.parse(legacyFile);
  legacy.custom.push({ ...legacy.defaults[0], name: '自定义' });
  assert.equal(parsePresetImport(JSON.stringify(legacy), 'encode').at(-1).name, '自定义');
});

test('当前导出格式和数组均可导入，保留 ID 和修订号并拒绝冲突', () => {
  const presets = [{ name: '编码', type: 'encode', id: 'original', revision: 7, params: { crf: 20 } }];
  const [a] = parsePresetImport('\uFEFF' + JSON.stringify({ type: 'encode', presets }), 'encode');
  const [b] = parsePresetImport(JSON.stringify(presets), 'encode');
  assert.equal(a.id, 'original');
  assert.equal(a.id, b.id);
  assert.equal(a.revision, 7);
  assert.deepEqual(parsePresetImport(JSON.stringify(presets), 'encode', [a]), []);
  assert.throws(() => parsePresetImport(JSON.stringify(presets), 'encode', [{ ...a, name: '不同' }]), /冲突/);
  assert.deepEqual(a.params, presets[0].params);
  assert.deepEqual(b.params, a.params);
});

test('导入时区分语法、结构、空列表、参数和错误类型', () => {
  assert.throws(() => parsePresetImport('{', 'encode'), /语法/);
  assert.throws(() => parsePresetImport('{}', 'encode'), /格式/);
  assert.throws(() => parsePresetImport('[]', 'encode'), /没有预设/);
  assert.throws(() => parsePresetImport('[{"params":{}},{}]', 'encode'), /第 2 条/);
  assert.throws(() => parsePresetImport(legacyFile, 'mix'), /类型不匹配/);
  assert.throws(() => parsePresetImport('[{"type":"mix","params":{}}]', 'encode'), /类型不匹配/);
});

function storageWith(entries) {
  const values = new Map(entries);
  return { getItem: (key) => values.get(key) ?? null };
}

test('全新安装的全部预设类型均为空', () => {
  const store = loadPresetStore(storageWith([]));
  assert.deepEqual(store, emptyPresetStore());
  for (const type of PRESET_TYPES) assert.deepEqual(store[type], []);
});

test('当前版本保留用户预设与显式空列表', () => {
  const custom = {
    version: PRESET_STORAGE_VERSION,
    presets: {
      encode: [{ id: 'user-encode', name: '用户编码', type: 'encode', params: { crf: 18 } }],
      mix: [],
    },
  };
  const store = loadPresetStore(storageWith([[PRESET_STORAGE_KEY, JSON.stringify(custom)]]));
  assert.equal(store.encode[0].id, 'user-encode');
  assert.equal(store.encode[0].revision, 1);
  assert.deepEqual(store.mix, []);
  assert.deepEqual(store.workflow, []);
});

test('旧版本迁移移除应用内置预设但保留用户自建预设', () => {
  const legacy = {
    version: 1,
    presets: {
      encode: [
        { id: 'enc-default-1', name: '旧内置', type: 'encode', params: {} },
        { id: 'user-encode', name: '用户编码', type: 'encode', params: { crf: 20 } },
      ],
      workflow: [
        { id: 'workflow-default-1', name: '旧内置流程', type: 'workflow', params: {} },
        { id: 'user-workflow', name: '用户流程', type: 'workflow', params: { steps: [] } },
      ],
    },
  };
  const store = loadPresetStore(storageWith([[LEGACY_PRESET_STORAGE_KEY, JSON.stringify(legacy)]]));
  assert.deepEqual(store.encode.map((preset) => preset.id), ['user-encode']);
  assert.deepEqual(store.workflow.map((preset) => preset.id), ['user-workflow']);
});

test('序列化只写入当前版本且不生成预设', () => {
  const serialized = JSON.parse(serializePresetStore(emptyPresetStore()));
  assert.equal(serialized.version, PRESET_STORAGE_VERSION);
  assert.deepEqual(serialized.presets, emptyPresetStore());
});

test('序列化与重新加载保持用户调整后的预设顺序', () => {
  const store = emptyPresetStore();
  store.encode = ['second', 'third', 'first'].map((id) => ({
    id,
    name: id,
    type: 'encode',
    params: {},
  }));

  const restored = loadPresetStore(storageWith([[
    PRESET_STORAGE_KEY,
    serializePresetStore(store),
  ]]));
  assert.deepEqual(restored.encode.map((preset) => preset.id), ['second', 'third', 'first']);
});
