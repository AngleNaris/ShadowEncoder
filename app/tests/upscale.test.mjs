import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import ts from 'typescript';

async function loadUpscaleModule() {
  const source = await readFile(new URL('../src/lib/upscale.ts', import.meta.url), 'utf8');
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText,
    {
      exports,
      require: (id) => {
        if (id === '@tauri-apps/api/core') return { invoke: async () => null };
        if (id === './ffmpeg') return { isTauriRuntime: () => false };
        return {};
      },
    },
  );
  return exports;
}

test('filterUpscaleModelsByKind 按图片/视频类型准确筛选模型', async () => {
  const { filterUpscaleModelsByKind } = await loadUpscaleModule();
  const models = [
    { id: 'hypir', label: 'HYPIR 2×', kind: 'image', compatible: true, installed: true, reason: '' },
    { id: 'seedvr2', label: 'SeedVR2 7B FP8', kind: 'image', compatible: true, installed: false, reason: '' },
    { id: 'recavsr', label: 'ReCaVSR INT8', kind: 'video', compatible: false, installed: false, reason: '显存不足' },
  ];

  assert.deepEqual(filterUpscaleModelsByKind(models, 'image').map((m) => m.id), ['hypir', 'seedvr2']);
  assert.deepEqual(filterUpscaleModelsByKind(models, 'video').map((m) => m.id), ['recavsr']);
});

test('resolveUpscaleModelSelection 尊重用户选择并在不可用时回退已安装或可安装模型', async () => {
  const { resolveUpscaleModelSelection } = await loadUpscaleModule();
  const models = [
    { id: 'hypir', label: 'HYPIR 2×', kind: 'image', compatible: true, installed: false, reason: '' },
    { id: 'seedvr2', label: 'SeedVR2 7B FP8', kind: 'image', compatible: true, installed: true, reason: '' },
    { id: 'recavsr', label: 'ReCaVSR INT8', kind: 'video', compatible: false, installed: false, reason: '显存不足' },
  ];

  // 默认优先选择兼容且已安装的模型
  assert.equal(resolveUpscaleModelSelection(models, 'image', '', false), 'seedvr2');
  // 用户显式选择兼容但未安装的模型时保持其选择
  assert.equal(resolveUpscaleModelSelection(models, 'image', 'hypir', true), 'hypir');
  // 用户未主动选择时刷新会自动切换到已安装的兼容模型
  assert.equal(resolveUpscaleModelSelection(models, 'image', 'hypir', false), 'seedvr2');
  // 全不兼容时返回空字符串
  assert.equal(resolveUpscaleModelSelection(models, 'video', 'recavsr', true), '');
});

test('normalizeTextRect 校验并钳制归一化文字保护区域', async () => {
  const { normalizeTextRect } = await loadUpscaleModule();
  const norm = (rect) => Array.from(normalizeTextRect(rect));

  assert.deepEqual(norm(null), []);
  assert.deepEqual(norm([]), []);
  assert.deepEqual(norm([0.1, 0.2, 0.3]), []);
  assert.deepEqual(norm([Number.NaN, 0.2, 0.3, 0.4]), []);
  assert.deepEqual(norm([0.1, 0.2, 0, 0.4]), []);
  assert.deepEqual(norm([0.1, 0.2, 0.00005, 0.4]), []);

  // 超出边界的值应被安全钳制到 [0, 1] 且 w/h 不越界
  assert.deepEqual(norm([-0.2, 0.8, 0.5, 0.5]), [0, 0.8, 0.5, 0.2]);
  assert.deepEqual(norm([0.1234567, 0.25, 0.5, 0.25]), [0.123457, 0.25, 0.5, 0.25]);
});

test('浏览器预览模式下超分命令返回清晰提示且取消操作安全无报错', async () => {
  const { upscaleStatus, upscaleDownload, upscaleRun, upscaleCancel } = await loadUpscaleModule();

  await assert.rejects(() => upscaleStatus(''), /Windows 桌面端/);
  await assert.rejects(() => upscaleDownload('', 'hypir'), /Windows 桌面端/);
  await assert.rejects(() => upscaleRun({
    modelDir: '',
    model: 'hypir',
    input: 'a.png',
    output: { mode: 'source' },
    autoText: true,
    rect: [],
  }), /Windows 桌面端/);
  await assert.doesNotReject(() => upscaleCancel());
});

test('KFL 2.0.0 交互与视觉回归契约：弹窗语义、MIN-7 溢出分层、直角图标与版本号一致', async () => {
  const [app, presets, icons, upscaleTab, theme] = await Promise.all([
    readFile(new URL('../src/App.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/presetSystem.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/icons.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/UpscaleTab.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/styles/theme.css', import.meta.url), 'utf8'),
  ]);

  assert.match(app, /const FALLBACK_APP_VERSION = "2\.2\.9";/);
  assert.match(app, /className="se-dialog se-settings-dialog"[\s\S]*role="dialog"[\s\S]*aria-modal="true"/);
  assert.match(app, /className="se-dialog se-update-dialog"[\s\S]*role="dialog"[\s\S]*aria-modal="true"/);
  assert.match(presets, /data-kfl-overflow="true"/);
  assert.match(presets, /aria-haspopup="menu"/);
  assert.doesNotMatch(icons, /<rect[^>]*rx=/);
  assert.doesNotMatch(theme, /\.se-crop-handle\s*\{[^}]*border-radius:\s*[1-9]/);
  assert.match(upscaleTab, /<IconCheck size=\{14\} \/>/);
});
