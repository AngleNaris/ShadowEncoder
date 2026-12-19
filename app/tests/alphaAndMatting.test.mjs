import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';
import ts from 'typescript';

async function loadTsModule(relPath, mocks = {}) {
  const source = await readFile(new URL(relPath, import.meta.url), 'utf8');
  const exports = {};
  vm.runInNewContext(
    ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText,
    {
      exports,
      require: (id) => {
        if (id in mocks) return mocks[id];
        if (id === '@tauri-apps/api/core') return { invoke: async () => null };
        if (id === '@tauri-apps/api/webview') return { getCurrentWebview: () => ({ listen: async () => () => {} }) };
        if (id === './ffmpeg') return { isTauriRuntime: () => false, cancelFfmpeg: async () => false };
        return {};
      },
    },
  );
  return exports;
}

test('左侧导航彻底移除分类并按 13 项创作者逻辑扁平排序', async () => {
  const [app, theme, icons] = await Promise.all([
    readFile(new URL('../src/App.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/styles/theme.css', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/icons.tsx', import.meta.url), 'utf8'),
  ]);

  assert.doesNotMatch(app, /NAV_GROUPS|se-rail-group-label|se-rail-group/);
  assert.doesNotMatch(theme, /\.se-rail-group/);

  const keys = Array.from(app.matchAll(/\{\s*key:\s*"([^"]+)",\s*label:\s*"([^"]+)"/g)).map((m) => m[1]);
  assert.deepEqual(keys, [
    'encode',
    'clip',
    'shot',
    'sequence',
    'gif',
    'webp',
    'upscale',
    'matting',
    'alpha',
    'mix',
    'check',
    'dit-backup',
    'dit-workflow',
  ]);
  assert.match(app, /se-settings-pages[\s\S]*<ModelManager /);
  assert.match(theme, /\.se-rail-nav > \.se-rail-item\s*\{\s*height: 52px/);
  assert.doesNotMatch(icons, /<rect[^>]*rx=/);
});

test('alpha.ts 准确匹配转码预设、校验 ProRes 422 HQ TV 范围约束并计算拼接尺寸', async () => {
  const alpha = await loadTsModule('../src/lib/alpha.ts');
  const {
    DEFAULT_ALPHA_CAPABILITIES,
    coerceAlphaRange,
    computeAlphaOutputDimensions,
    formatSelectionKey,
    matchEncodePresetToAlphaFormat,
    presetSelectionKey,
    resolveAlphaEncodingSelection,
  } = alpha;

  // ProRes 422 HQ 仅支持 TV 范围
  const prores422 = DEFAULT_ALPHA_CAPABILITIES.decompose.find((f) => f.id === 'prores422hq');
  const h264 = DEFAULT_ALPHA_CAPABILITIES.decompose.find((f) => f.id === 'h264');
  assert.equal(coerceAlphaRange('pc', prores422), 'tv');
  assert.equal(coerceAlphaRange('pc', h264), 'pc');

  // 预设匹配：与 Rust alpha.rs 规则严格对齐
  assert.equal(matchEncodePresetToAlphaFormat({ videoCodec: 'prores', container: 'mov', videoProfile: '4444' }, 'compose').compatible, true);
  assert.equal(matchEncodePresetToAlphaFormat({ videoCodec: 'prores', container: 'mov', videoProfile: '422hq' }, 'compose').compatible, false);
  assert.equal(matchEncodePresetToAlphaFormat({ videoCodec: 'prores', container: 'mov', videoProfile: '422hq' }, 'decompose').compatible, true);
  assert.equal(matchEncodePresetToAlphaFormat({ videoCodec: 'libx264', container: 'mp4', twoPass: true }, 'decompose').compatible, false);
  assert.equal(matchEncodePresetToAlphaFormat({ videoCodec: 'libx264', container: 'mp4', rateMode: 'filesize' }, 'decompose').compatible, false);

  const presets = [
    { id: 'p-h264', name: '常用 H264', params: { videoCodec: 'libx264', container: 'mp4', crf: 18 } },
    { id: 'p-422hq', name: '剪辑 422HQ', params: { videoCodec: 'prores', container: 'mov', videoProfile: '422hq' } },
  ];
  const resolvedPreset = resolveAlphaEncodingSelection(
    presetSelectionKey('p-422hq'),
    'decompose',
    DEFAULT_ALPHA_CAPABILITIES,
    presets,
  );
  assert.equal(resolvedPreset.formatId, undefined);
  assert.equal(resolvedPreset.effectiveFormat.id, 'prores422hq');
  assert.equal(resolvedPreset.supportsFullRange, false);

  const resolvedBuiltIn = resolveAlphaEncodingSelection(
    formatSelectionKey('h264'),
    'decompose',
    DEFAULT_ALPHA_CAPABILITIES,
    presets,
  );
  assert.equal(resolvedBuiltIn.formatId, 'h264');
  assert.equal(resolvedBuiltIn.supportsFullRange, true);

  // 尺寸推演（含奇数偶数对齐与拼接倍增）
  assert.deepEqual({ ...computeAlphaOutputDimensions(1920, 2160, 'compose', 'split', 'rgb_top') }, { width: 1920, height: 1080 });
  assert.equal(computeAlphaOutputDimensions(1920, 1081, 'compose', 'split', 'rgb_top'), null);
  assert.deepEqual({ ...computeAlphaOutputDimensions(1919, 1079, 'decompose', 'stack', 'alpha_top') }, { width: 1920, height: 2160 });
  assert.deepEqual({ ...computeAlphaOutputDimensions(1920, 1080, 'decompose', 'stack', 'alpha_left') }, { width: 3840, height: 1080 });
});

test('matting.ts 模型自动推荐、体积与指标格式化及扩展名过滤准确', async () => {
  const mediaExtensions = await loadTsModule('../src/lib/mediaExtensions.ts');
  const alpha = await loadTsModule('../src/lib/alpha.ts');
  const matting = await loadTsModule('../src/lib/matting.ts', {
    './mediaExtensions': mediaExtensions,
    './alpha': alpha,
  });
  const {
    FALLBACK_MATTING_MODELS,
    formatMattingBytes,
    formatMattingMetricsSummary,
    isMattingSupportedPath,
    resolveMattingModelSelection,
  } = matting;

  assert.equal(isMattingSupportedPath('portrait.png'), true);
  assert.equal(isMattingSupportedPath('clip.mov'), true);
  assert.equal(isMattingSupportedPath('voice.mp3'), false);
  assert.equal(formatMattingBytes(14_975_696), '14 MB');
  assert.equal(formatMattingBytes(940_840_787), '897 MB');

  const models = FALLBACK_MATTING_MODELS.map((m) => ({
    ...m,
    ready: m.id === 'ben2_base' || m.id === 'rvm_resnet50',
  }));
  assert.equal(resolveMattingModelSelection(models, '', false, 'hero.png'), 'ben2_base');
  assert.equal(resolveMattingModelSelection(models, '', false, 'clip.mp4'), 'rvm_resnet50');
  assert.equal(resolveMattingModelSelection(models, 'birefnet_matting', true, 'clip.mp4'), 'birefnet_matting');

  assert.match(
    formatMattingMetricsSummary({
      backend: 'directml',
      dmlNodes: 400,
      cpuNodes: 0,
      firstInferenceMs: 50,
      meanInferenceMs: 28.4,
      meanWarmInferenceMs: 24.1,
      meanFrameMs: 26,
      frames: 1,
      adapter: 'RTX 5060 Ti',
      deviceId: 0,
    }),
    /DirectML GPU · RTX 5060 Ti · 24\.1 ms · DML 400\/400/,
  );

  const uiMetrics = formatMattingMetricsSummary(
    {
      backend: 'mixed',
      dmlNodes: 251,
      cpuNodes: 9,
      firstInferenceMs: 50,
      meanInferenceMs: 28.4,
      meanWarmInferenceMs: 24.1,
      meanFrameMs: 26,
      frames: 1,
      adapter: 'RTX 5060 Ti',
      deviceId: 0,
    },
    { includeAdapter: false, includeNodes: false },
  );
  assert.equal(uiMetrics, 'DirectML + CPU 混合 · 24.1 ms');
  assert.equal(matting.MATTING_MODEL_META.rvm_resnet50.supportsDownsample, true);
  assert.equal(matting.MATTING_MODEL_META.rvm_resnet50.supportsTemporal, false);
  assert.equal(matting.MATTING_MODEL_META.ben2_base.supportsDownsample, false);
  assert.equal(matting.MATTING_MODEL_META.ben2_base.supportsTemporal, true);
  assert.equal(matting.MATTING_MODEL_META.birefnet_matting.supportsTemporal, true);
});

test('超分倍率跟随模型，旧后端与固定模型只用 2×', async () => {
  const { upscaleFactor, upscaleSuffix } = await loadTsModule('../src/lib/upscale.ts');
  const model = { suffix: '_Kandinsky_2x', scales: [1, 2, 4] };
  assert.equal(upscaleFactor(model, 4), 4);
  assert.equal(upscaleFactor(model, 3), 2);
  assert.equal(upscaleFactor({ scales: [2] }, 4), 2);
  assert.equal(upscaleFactor({}, 4), 2);
  assert.equal(upscaleSuffix(model, 4), '_Kandinsky_4x');
  assert.equal(upscaleSuffix(null, 2), '_RealESRGAN_2x');
});

test('upscale.ts 按所选媒体类型严格校验图片/视频模型就绪态', async () => {
  const mediaExtensions = await loadTsModule('../src/lib/mediaExtensions.ts');
  const upscale = await loadTsModule('../src/lib/upscale.ts', {
    './mediaExtensions': mediaExtensions,
  });
  const { evaluateUpscaleTargetReadiness } = upscale;

  const imgReady = { id: 'hypir', label: 'HYPIR 2×', kind: 'image', compatible: true, installed: true, reason: '' };
  const vidMissing = { id: 'recavsr', label: 'ReCaVSR INT8', kind: 'video', compatible: true, installed: false, reason: '' };
  const status = { gpu: 'RTX 5060 Ti', connected: true, models: [imgReady, vidMissing] };

  // 选中图片时放行
  assert.equal(evaluateUpscaleTargetReadiness({
    status,
    statusLoading: false,
    statusError: null,
    selectedImageModel: imgReady,
    selectedVideoModel: vidMissing,
    targetPaths: ['a.png'],
  }).ready, true);

  // 开启自动文字保护但未安装 OCR 模型时拦截，关闭后放行
  const statusMissingOcr = { ...status, textModel: { ready: false, state: 'missing' } };
  const ocrBlocked = evaluateUpscaleTargetReadiness({
    status: statusMissingOcr,
    statusLoading: false,
    statusError: null,
    selectedImageModel: imgReady,
    selectedVideoModel: vidMissing,
    targetPaths: ['a.png'],
    autoText: true,
  });
  assert.equal(ocrBlocked.ready, false);
  assert.match(ocrBlocked.reason, /文字保护模型/);
  assert.equal(evaluateUpscaleTargetReadiness({
    status: statusMissingOcr,
    statusLoading: false,
    statusError: null,
    selectedImageModel: imgReady,
    selectedVideoModel: vidMissing,
    targetPaths: ['a.png'],
    autoText: false,
  }).ready, true);

  // 选中视频但视频模型未装时拦截
  const vidCheck = evaluateUpscaleTargetReadiness({
    status,
    statusLoading: false,
    statusError: null,
    selectedImageModel: imgReady,
    selectedVideoModel: vidMissing,
    targetPaths: ['b.mp4'],
  });
  assert.equal(vidCheck.ready, false);
  assert.match(vidCheck.reason, /ReCaVSR INT8/);

  // 本地运行环境缺失时拦截并给出单一原因
  const offline = evaluateUpscaleTargetReadiness({
    status: { gpu: 'RTX 5060 Ti', connected: false, reason: '请安装 ONNX Runtime', models: [] },
    statusLoading: false,
    statusError: null,
    selectedImageModel: null,
    selectedVideoModel: null,
    targetPaths: ['a.png'],
  });
  assert.equal(offline.ready, false);
  assert.match(offline.reason, /ONNX Runtime/);
});

test('ffmpeg.ts parseVideoInfo 优先使用后端 has_alpha 且不误把 ProRes 422 标为透明', async () => {
  const ffmpeg = await loadTsModule('../src/lib/ffmpeg.ts', {
    './outputNaming': {},
    './workflowOutput': {},
    './workflowScript': {},
  });
  const { parseVideoInfo } = ffmpeg;

  const prores422 = parseVideoInfo({
    streams: [{ codec_type: 'video', codec_name: 'prores', pix_fmt: 'yuv422p10le', width: 1920, height: 1080, r_frame_rate: '30/1' }],
    format: { duration: '5.0' },
  });
  assert.equal(prores422.has_alpha, false);

  const vp9Alpha = parseVideoInfo({
    streams: [{ codec_type: 'video', codec_name: 'vp9', pix_fmt: 'yuv420p', tags: { alpha_mode: '1' }, width: 1280, height: 720, r_frame_rate: '24/1' }],
    format: { duration: '2.0' },
  });
  assert.equal(vp9Alpha.has_alpha, true);

  const backendExplicit = parseVideoInfo({
    has_alpha: true,
    streams: [{ codec_type: 'video', codec_name: 'h264', pix_fmt: 'yuv420p', width: 640, height: 360, r_frame_rate: '30/1' }],
    format: { duration: '1.0' },
  });
  assert.equal(backendExplicit.has_alpha, true);
});
