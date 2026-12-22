import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import ts from 'typescript';
import * as mediaExtensions from '../src/lib/mediaExtensions.ts';

async function loadUpscaleModule() {
  const source = await readFile(new URL('../src/lib/upscale.ts', import.meta.url), 'utf8');
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText,
    {
      exports,
      require: (id) => {
        if (id === './mediaExtensions') return mediaExtensions;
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

test('新机已连接 DirectML 时显示环境就绪，权重下载前仍拦截处理', async () => {
  const tab = await readFile(new URL('../src/components/UpscaleTab.tsx', import.meta.url), 'utf8');
  const environment = tab.slice(tab.indexOf('title="运行环境"'), tab.indexOf('title="超分模型"'));
  assert.match(environment, /statusLoading \?[\s\S]*: connected \?[\s\S]*已就绪/);
  assert.doesNotMatch(environment, /待安装|\.installed/);
  assert.match(environment, /打开模型管理/);

  const { resolveUpscaleModelSelection, evaluateUpscaleTargetReadiness } = await loadUpscaleModule();
  const models = ['image', 'video'].map(kind => ({
    id: 'real_esrgan_x2', label: 'Real-ESRGAN 2×', kind, compatible: true, installed: false,
  }));
  const request = {
    status: { connected: true, gpu: 'RTX 5060 · DirectML', models, textModel: { ready: false } },
    selectedImageModel: models[0], selectedVideoModel: models[1], targetPaths: ['a.png', 'b.mp4'],
  };
  for (const model of models) {
    assert.equal(resolveUpscaleModelSelection(models, model.kind, '', false), model.id);
  }
  assert.match(evaluateUpscaleTargetReadiness(request).reason, /Real-ESRGAN/);
  models.forEach(model => { model.installed = true; });
  assert.equal(evaluateUpscaleTargetReadiness(request).ready, true);
  assert.equal(evaluateUpscaleTargetReadiness({ ...request, autoText: true }).ready, false);
  request.status.connected = false;
  assert.equal(evaluateUpscaleTargetReadiness(request).ready, false);
});

test('缺专用 CUDA 环境可选择和下载模型，禁止执行，且不阻塞 DirectML', async () => {
  const { resolveUpscaleModelSelection, evaluateUpscaleTargetReadiness } = await loadUpscaleModule();
  const sr = { id: 'real_esrgan_x2', kind: 'image', compatible: true, installed: true };
  const cuda = { ...sr, id: 'hypir', runtimeReady: false, reason: '请安装 Encoder CUDA' };
  const models = [cuda, sr];
  const req = { status: { connected: true, models }, targetPaths: ['a.png'], selectedImageModel: cuda };
  assert.equal(resolveUpscaleModelSelection(models, 'image', '', false), sr.id);
  assert.equal(resolveUpscaleModelSelection(models, 'image', cuda.id, true), cuda.id);
  assert.equal(evaluateUpscaleTargetReadiness(req).reason, cuda.reason);
  assert.equal(evaluateUpscaleTargetReadiness({ ...req, selectedImageModel: sr }).ready, true);
  cuda.runtimeReady = true;
  assert.equal(evaluateUpscaleTargetReadiness(req).ready, true);
});

test('Kandinsky 仅供图片，缺少 ONNX 时仍可关闭 OCR 处理单图', async () => {
  const { resolveUpscaleModelSelection, evaluateUpscaleTargetReadiness } = await loadUpscaleModule();
  const image = { id: 'kandinsky_imagesr_2', kind: 'image', compatible: true, installed: true, reason: '' };
  const video = { id: 'real_esrgan_x2', kind: 'video', compatible: true, installed: true, reason: '' };
  const models = [{ ...video, kind: 'image' }, video, image];
  assert.equal(resolveUpscaleModelSelection(models, 'image', '', true), video.id);
  assert.equal(resolveUpscaleModelSelection(models, 'image', image.id, true), image.id);
  assert.equal(resolveUpscaleModelSelection(models, 'video', image.id, true), video.id);
  const req = {
    status: { connected: true, models, reason: '缺少 ONNX' },
    selectedImageModel: image, selectedVideoModel: null, targetPaths: ['sample.png'],
  };
  assert.equal(evaluateUpscaleTargetReadiness(req).ready, true);
  assert.equal(evaluateUpscaleTargetReadiness({ ...req, autoText: true }).ready, false);
  assert.equal(evaluateUpscaleTargetReadiness({ ...req, targetPaths: ['sample.png', 'clip.mp4'] }).ready, false);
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

test('设置、模型管理与倍率共用控件和过渡，维护操作保留在菜单内', async () => {
  const [app, manager, scale, css, modelsCss] = await Promise.all([
    'App.tsx', 'components/ModelManager.tsx', 'components/UpscaleTab.tsx', 'styles/theme.css', 'styles/models.css',
  ].map(file => readFile(new URL('../src/' + file, import.meta.url), 'utf8')));
  assert.match(app, /<SegmentedSwitch<SettingsPage>[\s\S]*<ui\.AnimatedSwitch transitionKey=\{page\}/);
  assert.match(app, /event\.animationName === "se-dialog-out"\) close\(\)/);
  assert.match(css, /\.se-settings-dialog \{[^}]*--layout-transition/);
  assert.match(manager, /<SegmentedSwitch ariaLabel="模型分类"[\s\S]*<ui\.AnimatedSwitch transitionKey=\{filter\}/);
  assert.match(manager, /<ui\.ContextMenu/);
  for (const label of ['校验模型', '删除模型', '恢复默认目录']) assert.ok(manager.includes(`label: '${label}'`));
  assert.doesNotMatch(manager, /<progress|<h2>模型管理|硬件符合要求/);
  assert.match(modelsCss, /pointer: fine[\s\S]*:focus-within[\s\S]*opacity: 0/);
  assert.match(scale, /<ui\.AnimatedSwitch className="se-upscale-scale"[\s\S]*se-upscale-scale-fixed[\s\S]*<SegmentedSwitch/);
  assert.match(css, /\.se-upscale-scale \{ min-height: 28px/);
});

test('KFL 2.0.0 交互与视觉回归契约：弹窗语义、MIN-7 溢出分层、直角图标与版本号一致', async () => {
  const [app, presets, icons, upscaleTab, theme] = await Promise.all([
    readFile(new URL('../src/App.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/presetSystem.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/icons.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/UpscaleTab.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/styles/theme.css', import.meta.url), 'utf8'),
  ]);

  const pkg = JSON.parse(await readFile(new URL('../package.json', import.meta.url), 'utf8'));
  assert.equal(app.match(/const FALLBACK_APP_VERSION = "([^"]+)";/)?.[1], pkg.version);
  assert.match(app, /className=\{`se-dialog se-settings-dialog[\s\S]*data-page=\{page\}[\s\S]*role="dialog"[\s\S]*aria-modal="true"/);
  assert.match(app, /className="se-dialog se-update-dialog"[\s\S]*role="dialog"[\s\S]*aria-modal="true"/);
  assert.match(presets, /data-kfl-overflow="true"/);
  assert.match(presets, /aria-haspopup="menu"/);
  assert.doesNotMatch(icons, /<rect[^>]*rx=/);
  assert.doesNotMatch(theme, /\.se-crop-handle\s*\{[^}]*border-radius:\s*[1-9]/);
  assert.match(upscaleTab, /<IconCheck size=\{14\} \/>/);
});

test('超分进度显示真实分块数，缺少总帧数的视频显示完成帧', async () => {
  const { formatUpscaleProgressDetail } = await loadUpscaleModule();
  const tile = { operation: 'run', detail: 'Kandinsky 分块增强 3/9', completed: 53, total: 100 };
  assert.equal(formatUpscaleProgressDetail(tile, '1/1'), '1/1 · Kandinsky 分块增强 3/9');
  assert.equal(formatUpscaleProgressDetail({ ...tile, detail: '逐帧增强', completed: 48, total: null }, '1/1'), '1/1 · 逐帧增强 · 第 48 帧');
});

test('运行中锁定设置，保留停止与 Esc，任务异常只使用一个共享弹窗', async () => {
  const app = await readFile(new URL('../src/App.tsx', import.meta.url), 'utf8');
  const tabs = await readFile(new URL('../src/components/tabs.tsx', import.meta.url), 'utf8');
  assert.match(app, /onClick=\{openSettings\}\s+disabled=\{task.running\}/);
  assert.match(tabs, /event.key !== 'Escape'.*isModalLayerOpen\(\)[\s\S]{0,100}runner.cancel\(\)/);
  assert.equal((tabs.match(/<TaskFailureDialog /g) ?? []).length, 1);
  assert.match(tabs, /runner.error && <TaskFailureDialog/);
});

test('超分参数按模型隔离，旧预设保持原生默认值', async () => {
  const { imageOptions } = await loadUpscaleModule();
  const options = (...args) => ({...imageOptions(...args)});
  const all = {kandinskyCreativity: 0, seedColor: 'wavelet', seedInputNoise: 0.05, seedLatentNoise: 0.02, hypirPrompt: '纹理'};
  assert.deepEqual(options('kandinsky_imagesr_2'), {kandinskyCreativity: 4});
  assert.deepEqual(options('kandinsky_imagesr_2', all), {kandinskyCreativity: 0});
  assert.deepEqual(options('hypir', all), {hypirPrompt: '纹理'});
  assert.deepEqual(options('seedvr2'), {seedColor:'lab', seedInputNoise:0, seedLatentNoise:0});
  assert.deepEqual(options('seedvr2', all), {seedColor:'wavelet', seedInputNoise:0.05, seedLatentNoise:0.02});
  for (const id of ['real_esrgan_x2','flashvsr_plus','recavsr']) assert.deepEqual(options(id, all), {});
});

test('预设只显示对应模型的原生选项', async () => {
  const { isPresetUiFieldVisible } = await import('../src/lib/presetUiRules.ts');
  const keys = ['kandinskyCreativity','seedColor','seedInputNoise','seedLatentNoise','hypirPrompt'];
  const visible = imageModel => keys.filter(key => isPresetUiFieldVisible('upscale', key, { imageModel }));
  assert.deepEqual(visible('kandinsky_imagesr_2'), keys.slice(0,1));
  assert.deepEqual(visible('seedvr2'), keys.slice(1,4));
  assert.deepEqual(visible('hypir'), ['hypirPrompt']);
  assert.deepEqual(visible('real_esrgan_x2'), []);
});

test('Manager owns runtime preparation and the app exposes only model operations', async () => {
  const read = path => readFile(new URL('../' + path, import.meta.url), 'utf8');
  const deps = JSON.parse(await read('runtime-deps.json'));
  assert.deepEqual(deps.map(d => [d.runtimeId, d.required, d.minVersion]), [
    ['ffmpeg', true, '9.0.0'], ['onnx-dml', false, '1.24.3'], ['encoder-cuda', false, '1.0.0'],
  ]);
  assert.match(await read('scripts/package-manager.mjs'), /runtime-deps\.json/);
  for (const file of ['src/components/ModelManager.tsx', 'src/lib/desktopActions.ts',
    'agent-cli/resources/commands.json', 'src-tauri/src/main.rs', 'src-tauri/src/ai/manager.rs']) {
    assert.doesNotMatch(await read(file), /runtime_install|install-runtime/);
  }
});
