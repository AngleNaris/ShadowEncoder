// 本地 DirectML / ONNX Runtime 抠图工作页（Wave 2A/2B）
import { mediaPanels } from '../lib/desktopBindings';
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import * as ui from './ui';
import VideoPlayer, { VideoPlayerVisibilityProvider, type VideoPlayerHandle } from './VideoPlayer';
import {
  ProcessButtons,
  ResultViewContent,
  ResultViewProgress,
  ResultViewTitle,
  ToolWorkspace,
  fileLogEvent,
  resolveTaskMediaFiles,
  useAgentMediaExport,
  useActiveMedia,
  useResultView,
  useTaskRunner,
} from './tabs';
import { PresetManager, usePresets } from './presetSystem';
import { AlphaEncodingSelect, AlphaLayoutPicker, SegmentedSwitch } from './AlphaControls';
import {
  IconCheck,
  IconImport,
  IconMatting,
  IconStop,
  IconModels,
  IconUpdate,
} from './icons';
import {
  DEFAULT_OUTPUT_FORM,
  OutputLocationGroup,
  toOutputSettings,
  normalizeOutputForm,
  type OutputFormState,
} from './OutputSettings';
import { useFileList } from '../lib/fileListContext';
import {
  cancelFfmpeg,
  formatTime,
  mediaPreviewUrl,
  previewFrame,
  readMediaFile,
} from '../lib/ffmpeg';
import { mediaExtension } from '../lib/mediaExtensions';
import {
  ALPHA_BACKGROUND_OPTIONS,
  DEFAULT_ALPHA_CAPABILITIES,
  coerceAlphaRange,
  formatSelectionKey,
  resolveAlphaEncodingSelection,
  type AlphaAudioPolicy,
  type AlphaBackground,
  type AlphaLayout,
  type AlphaRange,
} from '../lib/alpha';
import {
  FALLBACK_MATTING_MODELS,
  MATTING_MODEL_META,
  formatMattingBytes,
  formatMattingMetricsSummary,
  formatMattingProgressDetail,
  isMattingImagePath,
  isMattingSupportedPath,
  isMattingVideoPath,
  mattingDownload,
  mattingPreviewFrame,
  mattingRun,
  mattingStatus,
  resolveMattingModelSelection,
  subscribeMattingProgress,
  type MattingDevice,
  type MattingModelEntry,
  type MattingPreviewResult,
  type MattingStatus,
  type MattingVideoMode,
} from '../lib/matting';

type PreviewViewMode = 'rgba' | 'mask' | 'original';

const DOWNSAMPLE_OPTIONS: ui.ComboBoxOption[] = [
  { label: '自动（推荐）', value: 'auto' },
  { label: '0.25 · 极速', value: '0.25' },
  { label: '0.375 · 均衡', value: '0.375' },
  { label: '0.5 · 精细', value: '0.5' },
  { label: '1.0 · 原分辨率', value: '1' },
];

const MATTING_SPLIT_AUDIO_OPTIONS: ui.ComboBoxOption[] = [
  { label: '仅保留在 RGB 视频', value: 'rgb', tags: ['推荐'] },
  { label: 'RGB 与 Alpha 均保留', value: 'both' },
  { label: '移除音轨', value: 'mute' },
];

const MATTING_STACK_AUDIO_OPTIONS: ui.ComboBoxOption[] = [
  { label: '保留原片音轨', value: 'keep', tags: ['推荐'] },
  { label: '移除音轨', value: 'mute' },
];

function imageMimeFor(path: string): string {
  switch (mediaExtension(path)) {
    case 'png': return 'image/png';
    case 'jpg':
    case 'jpeg': return 'image/jpeg';
    case 'webp': return 'image/webp';
    case 'bmp': return 'image/bmp';
    default: return '';
  }
}

function MattingOriginalImage({ filePath }: { filePath: string }) {
  const blobUrlRef = useRef<string | null>(null);
  const tokenRef = useRef(0);
  const [src, setSrc] = useState('');
  const [stage, setStage] = useState<'asset' | 'blob' | 'ffmpeg' | 'failed'>('asset');
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);

  const revokeBlob = useCallback(() => {
    if (blobUrlRef.current) {
      URL.revokeObjectURL(blobUrlRef.current);
      blobUrlRef.current = null;
    }
  }, []);

  useEffect(() => {
    const token = ++tokenRef.current;
    revokeBlob();
    setNatural(null);
    if (!filePath) {
      setSrc('');
      setStage('asset');
      return undefined;
    }
    const direct = mediaPreviewUrl(filePath);
    if (direct) {
      setStage('asset');
      setSrc(direct);
    } else {
      setStage('blob');
      void readMediaFile(filePath)
        .then((bytes) => {
          if (token !== tokenRef.current) return;
          const copy = new Uint8Array(bytes.byteLength);
          copy.set(bytes);
          const url = URL.createObjectURL(new Blob([copy.buffer], { type: imageMimeFor(filePath) }));
          revokeBlob();
          blobUrlRef.current = url;
          setSrc(url);
        })
        .catch(() => {
          if (token !== tokenRef.current) return;
          setStage('failed');
        });
    }
    return () => {
      tokenRef.current += 1;
      revokeBlob();
    };
  }, [filePath, revokeBlob]);

  const handleError = () => {
    const token = tokenRef.current;
    if (stage === 'asset') {
      setStage('blob');
      void readMediaFile(filePath)
        .then((bytes) => {
          if (token !== tokenRef.current) return;
          const copy = new Uint8Array(bytes.byteLength);
          copy.set(bytes);
          const url = URL.createObjectURL(new Blob([copy.buffer], { type: imageMimeFor(filePath) }));
          revokeBlob();
          blobUrlRef.current = url;
          setSrc(url);
        })
        .catch(() => {
          if (token !== tokenRef.current) return;
          setStage('ffmpeg');
          void loadFallback(token);
        });
      return;
    }
    if (stage === 'blob') {
      setStage('ffmpeg');
      void loadFallback(token);
      return;
    }
    setStage('failed');
  };

  const loadFallback = async (token: number) => {
    try {
      const bytes = await previewFrame(filePath, 0, 1280);
      if (token !== tokenRef.current) return;
      const copy = new Uint8Array(bytes.byteLength);
      copy.set(bytes);
      const url = URL.createObjectURL(new Blob([copy.buffer], { type: 'image/jpeg' }));
      revokeBlob();
      blobUrlRef.current = url;
      setSrc(url);
    } catch {
      if (token !== tokenRef.current) return;
      setStage('failed');
    }
  };

  const filename = filePath.split(/[/\\]/).filter(Boolean).pop() || filePath;
  return (
    <div className="se-matting-stage-fill">
      {src && stage !== 'failed' ? (
        <img
          className="se-matting-preview-img"
          src={src}
          alt={filename}
          draggable={false}
          onLoad={(event) => {
            setNatural({ width: event.currentTarget.naturalWidth, height: event.currentTarget.naturalHeight });
          }}
          onError={handleError}
        />
      ) : (
        <div className="se-player-overlay" aria-live="polite">
          <IconMatting size={34} />
          <span className="se-player-hint">
            {stage === 'failed' ? '无法解码图片原图预览（仍可执行抠图）' : '正在加载原图预览...'}
          </span>
        </div>
      )}
      {natural && stage !== 'ffmpeg' && (
        <span className="se-matting-corner-tag">{natural.width}×{natural.height}</span>
      )}
    </div>
  );
}

export function MattingTab({ onManageModels }: { onManageModels: () => void }) {
  useAgentMediaExport('matting');
  const fl = useFileList();
  const t = useTaskRunner();
  const { presets: encodePresets } = usePresets('encode');
  const playerRef = useRef<VideoPlayerHandle>(null);
  const currentTimeRef = useRef(0);
  const [resultView, setResultView] = useResultView(t.running);

  const [status, setStatus] = useState<MattingStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState(false);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [downloadingModel, setDownloadingModel] = useState<string | null>(null);

  const [modelId, setModelId] = useState('rvm_resnet50');
  const userPickedModelRef = useRef(false);
  const [device, setDevice] = useState<MattingDevice>('auto');
  const [adapterId, setAdapterId] = useState<number | null>(null);
  const [downsampleChoice, setDownsampleChoice] = useState<string>('auto');
  const [temporal, setTemporal] = useState(true);

  // 输出配置（图片 + 视频透明 / 2文件拆解 / 4方向拼接）
  const [imageSaveMask, setImageSaveMask] = useState(false);
  const [videoMode, setVideoMode] = useState<MattingVideoMode>('transparent');
  const [transparentEncoding, setTransparentEncoding] = useState<string>(formatSelectionKey('prores4444'));
  const [opaqueEncoding, setOpaqueEncoding] = useState<string>(formatSelectionKey('h264'));
  const [maskEncoding, setMaskEncoding] = useState<string>('follow');
  const [stackLayout, setStackLayout] = useState<AlphaLayout>('alpha_top');
  const [background, setBackground] = useState<AlphaBackground>('black');
  const [splitAudio, setSplitAudio] = useState<'rgb' | 'both' | 'mute'>('rgb');
  const [stackAudio, setStackAudio] = useState<'keep' | 'mute'>('keep');
  const [stackRange, setStackRange] = useState<AlphaRange>('tv');

  const [presetName, setPresetName] = useState('');
  const [output, setOutput] = useState<OutputFormState>(() => ({ ...DEFAULT_OUTPUT_FORM }));
  const setOutputField = useCallback((key: keyof OutputFormState, value: string) => {
    setOutput((current) => ({ ...current, [key]: value }));
  }, []);

  // 当前帧试抠预览状态
  const presetParams = {
    modelId, device, adapterId: adapterId ?? -1, downsampleChoice, temporal, imageSaveMask,
    videoMode, transparentEncoding, opaqueEncoding, maskEncoding, stackLayout, background,
    splitAudio, stackAudio, stackRange, ...output,
  };
  const [previewMode, setPreviewMode] = useState<PreviewViewMode>('original');
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [previewResult, setPreviewResult] = useState<MattingPreviewResult | null>(null);
  const [previewPath, setPreviewPath] = useState<string>('');
  const previewTokenRef = useRef(0);
  const previewCancelledRef = useRef(false);

  const activePath = fl.activePath ?? '';
  const activePathRef = useRef(activePath);
  activePathRef.current = activePath;
  const activeIsImage = Boolean(activePath && isMattingImagePath(activePath));
  const activeIsVideo = Boolean(activePath && isMattingVideoPath(activePath));
  const activeVideo = useActiveMedia(activeIsVideo ? activePath : null, true);

  useEffect(() => {
    currentTimeRef.current = 0;
    if (previewPath !== activePath) {
      previewTokenRef.current += 1;
      setPreviewResult(null);
      setPreviewError(null);
      setPreviewMode('original');
      setPreviewPath(activePath);
    }
  }, [activePath, previewPath]);

  const refreshStatus = useCallback(async () => {
    setStatusLoading(true);
    setStatusError(null);
    try {
      const next = await mattingStatus();
      setStatus(next);
      setModelId((current) => resolveMattingModelSelection(
        next.models,
        current,
        userPickedModelRef.current,
        activePathRef.current || null,
      ));
      setDevice((current) => {
        if (current === 'directml' && !next.directmlAvailable) return 'auto';
        if (current === 'cpu' && !next.cpuFallback) return 'auto';
        return current;
      });
      if (next.adapters.length > 0) {
        setAdapterId((cur) => (cur !== null && next.adapters.some((a) => a.id === cur) ? cur : next.adapters[0].id));
      } else {
        setAdapterId(null);
      }
    } catch (error: any) {
      setStatusError(String(error?.message || error || '无法检测抠图运行环境'));
      setStatus(null);
    } finally {
      setStatusLoading(false);
    }
  }, []);

  useEffect(() => {
    const refresh = () => { void refreshStatus(); };
    refresh();
    window.addEventListener('ai-models-changed', refresh);
    return () => window.removeEventListener('ai-models-changed', refresh);
  }, [refreshStatus]);

  // 仅在用户尚未手动选型时，随当前素材类型（图片/视频）自动匹配推荐模型，不重复探测后端
  useEffect(() => {
    if (!status?.models?.length || userPickedModelRef.current) return;
    setModelId((current) => resolveMattingModelSelection(
      status.models,
      current,
      false,
      activePath || null,
    ));
  }, [activePath, status]);

  const models: readonly MattingModelEntry[] = status?.models?.length ? status.models : FALLBACK_MATTING_MODELS;
  const selectedModel = useMemo(
    () => models.find((item) => item.id === modelId) ?? models[0] ?? null,
    [modelId, models],
  );
  const selectedMeta = selectedModel ? MATTING_MODEL_META[selectedModel.id] : undefined;

  const alphaCapabilities = status?.formats?.output?.video ?? DEFAULT_ALPHA_CAPABILITIES;
  const resolvedTransparent = resolveAlphaEncodingSelection(
    transparentEncoding,
    'compose',
    alphaCapabilities,
    encodePresets,
  );
  const resolvedOpaque = resolveAlphaEncodingSelection(
    opaqueEncoding,
    'decompose',
    alphaCapabilities,
    encodePresets,
  );
  const resolvedMask = maskEncoding === 'follow'
    ? resolvedOpaque
    : resolveAlphaEncodingSelection(maskEncoding, 'decompose', alphaCapabilities, encodePresets);
  const effectiveStackRange = coerceAlphaRange(stackRange, resolvedOpaque.effectiveFormat);

  const runtimeReady = Boolean(status && (status.directmlAvailable || status.cpuFallback));
  const modelReady = Boolean(runtimeReady && selectedModel?.ready);

  const previewKindIsImage = useMemo(() => {
    if (activeIsImage) return true;
    if (activeIsVideo) return false;
    const first = fl.selectedPaths.find(isMattingSupportedPath) ?? fl.allPaths.find(isMattingSupportedPath);
    return Boolean(first && isMattingImagePath(first));
  }, [activeIsImage, activeIsVideo, fl.allPaths, fl.selectedPaths]);

  const outputPreviewExtension = previewKindIsImage
    ? 'png'
    : (videoMode === 'transparent'
      ? resolvedTransparent.effectiveFormat.container
      : resolvedOpaque.effectiveFormat.container);
  const outputPreviewSuffix = previewKindIsImage
    ? '_matte'
    : (videoMode === 'transparent'
      ? '_matte'
      : (videoMode === 'stack' ? '_packed' : '_rgb'));

  const downsampleRatio = useMemo(() => {
    if (!selectedMeta?.supportsDownsample || downsampleChoice === 'auto') return undefined;
    const parsed = Number(downsampleChoice);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : undefined;
  }, [downsampleChoice, selectedMeta?.supportsDownsample]);

  const modelOptions = useMemo<ui.ComboBoxOption[]>(() => models.map((item) => {
    const meta = MATTING_MODEL_META[item.id];
    const isDownloading = downloadingModel === item.id;
    const statusTag = isDownloading ? '下载中' : (item.ready ? '已就绪' : '未下载');
    const sizeText = formatMattingBytes(item.bytes);
    return {
      label: meta?.title ?? item.name,
      value: item.id,
      group: meta?.tierLabel ?? '抠图模型',
      tags: [statusTag],
      description: meta?.summary ? `${sizeText} · ${meta.summary}` : sizeText,
    };
  }), [downloadingModel, models]);

  const installSelectedModel = (entry: MattingModelEntry) => {
    if (t.running || previewLoading || statusLoading || !runtimeReady) return;
    setResultView('logs');
    void t.start(async () => {
      setDownloadingModel(entry.id);
      const label = MATTING_MODEL_META[entry.id]?.title ?? entry.name;
      const unlisten = await subscribeMattingProgress((event) => {
        if (t.isCancelled()) return;
        if (event.phase !== 'download' || event.model !== entry.id) return;
        if (typeof event.percent === 'number' && Number.isFinite(event.percent)) {
          t.setProgress(Math.round(event.percent));
        }
        t.setDetail(formatMattingProgressDetail(event, label));
      });
      try {
        t.setDetail(`正在下载 ${label} (${formatMattingBytes(entry.bytes)})...`);
        t.setProgress(0);
        t.appendLog(`开始下载抠图模型：${label} (${formatMattingBytes(entry.bytes)} · ${entry.license})`);
        if (status?.modelDir) {
          t.appendLog(`模型目录：${status.modelDir}`);
        }
        await mattingDownload(entry.id);
        if (t.isCancelled()) return;
        t.setProgress(100);
        t.setPass(1);
        t.appendLog(`[PASS] 抠图模型 ${label} 下载并校验完成`);
      } finally {
        unlisten();
        setDownloadingModel(null);
        await refreshStatus();
      }
    });
  };

  const cancelPreviewFrame = () => {
    if (!previewLoading) return;
    previewCancelledRef.current = true;
    void cancelFfmpeg().catch(() => {});
  };

  const runPreviewFrame = async () => {
    if (!activePath || !isMattingSupportedPath(activePath) || !selectedModel || !modelReady || previewLoading || t.running) {
      return;
    }
    const requestPath = activePath;
    const token = ++previewTokenRef.current;
    previewCancelledRef.current = false;
    const timeSec = activeIsVideo
      ? Math.max(0, playerRef.current?.getCurrentTime() ?? currentTimeRef.current ?? 0)
      : 0;
    setPreviewLoading(true);
    setPreviewError(null);
    try {
      const result = await mattingPreviewFrame({
        input: requestPath,
        timeSec,
        model: selectedModel.id,
        options: {
          device,
          deviceId: device === 'cpu' ? null : adapterId,
          downsampleRatio,
          temporal: selectedMeta?.supportsTemporal ? temporal : false,
          mask: true,
        },
      });
      if (token !== previewTokenRef.current || activePathRef.current !== requestPath) return;
      setPreviewResult(result);
      setPreviewPath(requestPath);
      setPreviewMode('rgba');
    } catch (error: any) {
      if (token !== previewTokenRef.current || previewCancelledRef.current) return;
      const message = String(error?.message || error || '当前帧试抠失败');
      if (message.includes('已取消')) return;
      setPreviewError(message);
    } finally {
      if (token === previewTokenRef.current) {
        previewCancelledRef.current = false;
        setPreviewLoading(false);
      }
    }
  };

  const runBatch = (targets: string[]) => {
    if (!selectedModel) return;
    const snapModel = selectedModel;
    const snapModelLabel = MATTING_MODEL_META[snapModel.id]?.title ?? snapModel.name;
    const snapDevice = device;
    const snapAdapterId = device === 'cpu' ? null : adapterId;
    const snapDownsample = downsampleRatio;
    const snapTemporal = selectedMeta?.supportsTemporal ? temporal : false;
    const snapImageMask = imageSaveMask;
    const snapVideoMode = videoMode;
    const snapTransparent = resolvedTransparent;
    const snapOpaque = resolvedOpaque;
    const snapMaskFollow = maskEncoding === 'follow';
    const snapMask = resolvedMask;
    const snapLayout = stackLayout;
    const snapBackground = background;
    const snapAudio: AlphaAudioPolicy = videoMode === 'stack' ? stackAudio : splitAudio;
    const snapRange = effectiveStackRange;
    const outputSettings = toOutputSettings(output, presetName);

    void t.start(async () => {
      const files = await resolveTaskMediaFiles(
        fl.resolveLeafPaths,
        targets,
        isMattingSupportedPath,
        t.appendLog,
      );
      if (files.length === 0) return;

      let ok = 0;
      let bad = 0;
      const outputs: string[] = [];
      let activeIndex = 0;
      let activeFileName = '';

      const unlisten = await subscribeMattingProgress((event) => {
        if (t.isCancelled()) return;
        if (event.phase === 'download') return;
        const pct = typeof event.percent === 'number' && Number.isFinite(event.percent)
          ? Math.max(0, Math.min(100, event.percent))
          : 0;
        const overall = Math.round(((activeIndex + pct / 100) / files.length) * 100);
        t.setProgress(Math.min(99, overall));
        t.setDetail(`(${activeIndex + 1}/${files.length}) ${formatMattingProgressDetail(event, snapModelLabel, activeFileName)}`);
      });

      try {
        for (let i = 0; i < files.length; i += 1) {
          if (t.isCancelled()) break;
          const file = files[i];
          const isImg = isMattingImagePath(file);
          activeIndex = i;
          activeFileName = file.split(/[/\\]/).pop() || file;
          t.appendLog(fileLogEvent('file_start', file, i, files.length, 'normal', `使用 ${snapModelLabel} 抠图`));
          t.setDetail(`(${i + 1}/${files.length}) ${snapModelLabel} · ${activeFileName}`);
          t.setProgress(Math.round((i / files.length) * 100));

          const runOptions = {
            device: snapDevice,
            deviceId: snapAdapterId,
            downsampleRatio: snapDownsample,
            temporal: snapTemporal,
            mode: isImg ? 'transparent' as const : snapVideoMode,
            mask: isImg ? snapImageMask : false,
            format: snapVideoMode === 'transparent' ? snapTransparent.formatId : snapOpaque.formatId,
            preset: snapVideoMode === 'transparent' ? snapTransparent.presetPayload : snapOpaque.presetPayload,
            alphaOptions: !isImg && snapVideoMode !== 'transparent'
              ? {
                mode: snapVideoMode,
                layout: snapVideoMode === 'stack' ? snapLayout : undefined,
                background: snapBackground,
                audio: snapAudio,
                range: snapRange,
                format: snapOpaque.formatId,
                preset: snapOpaque.presetPayload,
                maskFormat: snapVideoMode === 'split' && !snapMaskFollow ? snapMask.formatId : undefined,
                maskPreset: snapVideoMode === 'split' && !snapMaskFollow ? snapMask.presetPayload : undefined,
              }
              : undefined,
          };

          try {
            const items = await mattingRun({
              inputs: [file],
              model: snapModel.id,
              options: runOptions,
              outputOptions: outputSettings,
            });
            if (t.isCancelled()) break;
            const item = items[0];
            if (!item || item.error) {
              throw new Error(item?.error || '未返回抠图结果');
            }
            ok += 1;
            t.setPass(ok);
            outputs.push(...item.outputs);
            for (const p of item.outputs) t.appendLog(`[PASS] ${p}`);
            const metricsText = formatMattingMetricsSummary(item.metrics);
            t.appendLog(fileLogEvent(
              'file_end',
              file,
              i,
              files.length,
              'pass',
              metricsText ? `抠图完成 · ${metricsText}` : '抠图完成',
            ));
          } catch (error: any) {
            if (t.isCancelled()) break;
            bad += 1;
            t.setFail(bad);
            t.appendLog(`[FAIL] ${file}: ${error?.message || error}`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '抠图失败'));
          }
          if (t.isCancelled()) break;
        }
      } finally {
        unlisten();
      }

      if (!t.isCancelled()) t.setProgress(100);
      t.setOutputPaths(outputs);
      if (bad > 0 && ok === 0 && !t.isCancelled()) {
        throw new Error(`全部失败 (${bad})`);
      }
    });
  };

  const disabledReason = useMemo(() => {
    if (previewLoading) return '正在执行当前帧试抠，请稍候或先取消试抠';
    if (statusLoading) return '正在检测抠图运行环境...';
    if (statusError) return statusError;
    if (!runtimeReady) return status?.reason || '缺少本地 ONNX Runtime DirectML 运行时';
    if (!selectedModel) return '请先选择抠图模型';
    if (!selectedModel.ready) return `请先下载所选模型 ${selectedMeta?.title ?? selectedModel.name}`;
    return undefined;
  }, [modelReady, previewLoading, runtimeReady, selectedMeta?.title, selectedModel, status?.reason, statusError, statusLoading]);

  const envTone = statusLoading
    ? 'running'
    : statusError || !runtimeReady
      ? 'error'
      : status?.directmlAvailable
        ? 'success'
        : 'warning';
  const envBadgeText = statusLoading
    ? '检测中'
    : statusError || !runtimeReady
      ? '未就绪'
      : status?.directmlAvailable
        ? 'DirectML'
        : 'CPU 模式';

  const hasPreviewImage = Boolean(previewResult && previewPath === activePath);
  const showNativeVideo = activeIsVideo && (previewMode === 'original' || !hasPreviewImage);
  const canPreviewFrame = Boolean(
    activePath && isMattingSupportedPath(activePath) && modelReady && !previewLoading && !t.running,
  );
  useEffect(() => {
    mediaPanels.matting = (_, [mode]) => {
      if (mode === 'status') return { mode: previewMode, loading: previewLoading, error: previewError,
        path: activePath, available: hasPreviewImage, metrics: hasPreviewImage ? previewResult?.metrics : null };
      if (mode === 'run' && canPreviewFrame) void runPreviewFrame();
      else if (mode === 'cancel' && previewLoading) cancelPreviewFrame();
      else if (mode === 'original' || (mode === 'rgba' && hasPreviewImage) ||
          (mode === 'mask' && hasPreviewImage && previewResult?.maskPng)) setPreviewMode(mode);
      else throw new Error('当前帧不可用，请检查模型、素材和预览状态');
      return { accepted: true };
    };
    return () => { delete mediaPanels.matting; };
  });

  const activeFilename = activePath ? (activePath.split(/[/\\]/).filter(Boolean).pop() || activePath) : '';

  return (
    <ToolWorkspace
      params={
        <>
          <PresetManager type="matting" currentParams={presetParams} initialValues={presetParams}
            onApply={(p, name) => {
              setPresetName(name ?? '');
              userPickedModelRef.current = true;
              setModelId(p.modelId || 'rvm_resnet50');
              setDevice(p.device ?? 'auto');
              setAdapterId(p.adapterId >= 0 ? p.adapterId : null);
              setDownsampleChoice(p.downsampleChoice ?? 'auto');
              setTemporal(p.temporal !== false);
              setImageSaveMask(!!p.imageSaveMask);
              setVideoMode(p.videoMode ?? 'transparent');
              setTransparentEncoding(p.transparentEncoding || 'fmt:prores4444');
              setOpaqueEncoding(p.opaqueEncoding || 'fmt:h264');
              setMaskEncoding(p.maskEncoding || 'follow');
              setStackLayout(p.stackLayout ?? 'alpha_top');
              setBackground(p.background ?? 'black');
              setSplitAudio(p.splitAudio ?? 'rgb');
              setStackAudio(p.stackAudio ?? 'keep');
              setStackRange(p.stackRange ?? 'tv');
              setOutput(normalizeOutputForm(p));
            }}
            fieldOptions={key => {
              if (key === 'modelId') return modelOptions;
              if (key === 'downsampleChoice') return DOWNSAMPLE_OPTIONS;
              if (key === 'adapterId') return [{ value: -1, label: '自动选择' },
                ...(status?.adapters ?? []).map(a => ({ value: a.id, label: a.name }))];
            }}
          />
          <ui.ParamGroup
            title="运行环境"
            aside={(
              <div className="se-upscale-env-aside">
                <ui.StatusBadge text={envBadgeText} tone={envTone} />
                <ui.Button
                  className="se-icon-btn"
                  icon={<IconModels size={14} />}
                  title="打开设置中的模型管理"
                  ariaLabel="模型管理"
                  disabled={t.running}
                  onClick={onManageModels}
                />
                <ui.Button
                  className="se-icon-btn"
                  icon={<IconUpdate size={14} />}
                  title="重新检测抠图环境与模型"
                  ariaLabel="重新检测抠图环境与模型"
                  disabled={statusLoading || t.running}
                  onClick={() => { void refreshStatus(); }}
                />
              </div>
            )}
          >
            {statusError ? (
              <ui.WarnLabel>{statusError}</ui.WarnLabel>
            ) : (
              <div className="se-option-stack">
                <ui.FieldGrid tight>
                  <ui.FieldLabel>推理显卡</ui.FieldLabel>
                  <span className="se-upscale-env-val" title={status?.gpu || ''}>
                    {statusLoading && !status
                      ? '正在检测...'
                      : (status?.gpu || (status?.cpuFallback ? '未检测到支持 DirectML 的显卡（使用 CPU）' : '未检测到设备'))}
                  </span>
                  <ui.FieldLabel>推理方式</ui.FieldLabel>
                  <SegmentedSwitch
                    compact
                    ariaLabel="抠图推理方式"
                    value={device}
                    disabled={t.running || previewLoading || !runtimeReady}
                    onChange={setDevice}
                    options={[
                      { value: 'auto', label: '自动' },
                      { value: 'directml', label: 'DirectML', disabled: !status?.directmlAvailable },
                      { value: 'cpu', label: 'CPU', disabled: !status?.cpuFallback },
                    ]}
                  />
                  {status && status.adapters.length > 1 && device !== 'cpu' && (
                    <>
                      <ui.FieldLabel>GPU 选择</ui.FieldLabel>
                      <ui.ComboBox
                        value={adapterId ?? status.adapters[0].id}
                        options={status.adapters.map((adapter) => ({
                          label: adapter.name,
                          value: adapter.id,
                          description: adapter.dedicatedBytes > 0
                            ? `专用显存 ${(adapter.dedicatedBytes / (1024 ** 3)).toFixed(0)} GB`
                            : undefined,
                        }))}
                        disabled={t.running}
                        onChange={(next) => setAdapterId(Number(next))}
                      />
                    </>
                  )}
                </ui.FieldGrid>
                {status?.reason && <ui.WarnLabel>{status.reason}</ui.WarnLabel>}
              </div>
            )}
          </ui.ParamGroup>

          {activeIsVideo && activeVideo.info && (
            <ui.VideoInfo>
              视频 · {activeVideo.info.width}×{activeVideo.info.height} · {activeVideo.info.fps.toFixed(2)}fps · {formatTime(activeVideo.info.duration)}
            </ui.VideoInfo>
          )}

          <ui.ParamGroup title="抠图模型">
            <div className="se-option-stack">
              <ui.FieldGrid tight>
                <ui.FieldLabel>三档模型</ui.FieldLabel>
                <ui.ComboBox
                  value={selectedModel?.id ?? ''}
                  options={modelOptions}
                  disabled={t.running}
                  onChange={(next) => {
                    userPickedModelRef.current = true;
                    setModelId(String(next));
                  }}
                />
              </ui.FieldGrid>

              {selectedModel && (
                <div className="se-matting-model-card">
                  <div className="se-matting-model-head">
                    <span className="se-matting-model-tier">{selectedMeta?.tierLabel ?? '抠图模型'}</span>
                    <span className="se-matting-model-meta">
                      {formatMattingBytes(selectedModel.bytes)} · {selectedModel.license}
                    </span>
                  </div>
                  {selectedMeta?.summary && (
                    <div className="se-matting-model-desc">{selectedMeta.summary}</div>
                  )}
                  <div className="se-upscale-model-action-row">
                    {selectedModel.ready ? (
                      <span className="se-upscale-text-ready">
                        <IconCheck size={13} />
                        模型已就绪
                      </span>
                    ) : (
                      <>
                        <span className="se-upscale-model-action-note">
                          {downloadingModel === selectedModel.id
                            ? '正在按需下载并校验模型...'
                            : '按需下载（不内置安装包）'}
                        </span>
                        <ui.Button
                          icon={<IconImport size={14} />}
                          disabled={t.running || previewLoading || statusLoading || !runtimeReady}
                          onClick={() => installSelectedModel(selectedModel)}
                        >
                          {downloadingModel === selectedModel.id ? '下载中...' : '下载模型'}
                        </ui.Button>
                      </>
                    )}
                  </div>
                </div>
              )}

              {(selectedMeta?.supportsDownsample || selectedMeta?.supportsTemporal) && (
                <div className="se-upscale-rect-box">
                  {selectedMeta?.supportsDownsample && (
                    <ui.FieldGrid tight>
                      <ui.FieldLabel>降采样倍率</ui.FieldLabel>
                      <ui.ComboBox
                        value={downsampleChoice}
                        options={DOWNSAMPLE_OPTIONS}
                        disabled={t.running || previewLoading}
                        onChange={(next) => setDownsampleChoice(String(next))}
                      />
                    </ui.FieldGrid>
                  )}
                  {selectedMeta?.supportsTemporal && (
                    <ui.Checkbox checked={temporal} disabled={t.running || previewLoading} onChange={setTemporal}>
                      启用视频帧间时序平滑
                    </ui.Checkbox>
                  )}
                </div>
              )}
            </div>
          </ui.ParamGroup>

          <ui.ParamGroup title="输出形态">
            <div className="se-option-stack">
              <div className="se-matting-subhead">图片输出（透明 PNG）</div>
              <ui.Checkbox checked={imageSaveMask} disabled={t.running} onChange={setImageSaveMask}>
                同时导出黑白遮罩 PNG（_alpha.png）
              </ui.Checkbox>

              <div className="se-upscale-rect-box">
                <div className="se-matting-subhead">视频输出</div>
                <SegmentedSwitch
                  compact
                  ariaLabel="抠图视频输出形态"
                  value={videoMode}
                  disabled={t.running}
                  onChange={setVideoMode}
                  options={[
                    { value: 'transparent', label: '透明视频' },
                    { value: 'split', label: '2 文件拆解' },
                    { value: 'stack', label: '4 方向拼接' },
                  ]}
                />

                {videoMode === 'transparent' ? (
                  <>
                    <ui.FieldGrid tight>
                      <ui.FieldLabel>透明编码</ui.FieldLabel>
                      <AlphaEncodingSelect
                        kind="compose"
                        value={transparentEncoding}
                        capabilities={alphaCapabilities}
                        disabled={t.running}
                        onChange={setTransparentEncoding}
                      />
                    </ui.FieldGrid>
                    <ui.HintLabel>
                      输出 {resolvedTransparent.effectiveFormat.container.toUpperCase()} · {resolvedTransparent.effectiveFormat.pixelFormat}，保留原片音轨与 VFR 时间戳。
                    </ui.HintLabel>
                  </>
                ) : (
                  <>
                    {videoMode === 'stack' && (
                      <div className="se-alpha-subblock">
                        <ui.FieldLabel>拼接方向</ui.FieldLabel>
                        <AlphaLayoutPicker
                          order="decompose"
                          ariaLabel="抠图拼接方向"
                          value={stackLayout}
                          disabled={t.running}
                          onChange={setStackLayout}
                        />
                      </div>
                    )}

                    <ui.FieldGrid tight>
                      <ui.FieldLabel>RGB 底色</ui.FieldLabel>
                      <ui.ComboBox
                        value={background}
                        options={ALPHA_BACKGROUND_OPTIONS.map((item) => ({
                          label: item.label,
                          value: item.value,
                          description: item.hint,
                        }))}
                        disabled={t.running}
                        onChange={(next) => setBackground(next as AlphaBackground)}
                      />
                      <ui.FieldLabel>音轨策略</ui.FieldLabel>
                      {videoMode === 'split' ? (
                        <ui.ComboBox
                          value={splitAudio}
                          options={MATTING_SPLIT_AUDIO_OPTIONS}
                          disabled={t.running}
                          onChange={(next) => setSplitAudio(next as 'rgb' | 'both' | 'mute')}
                        />
                      ) : (
                        <ui.ComboBox
                          value={stackAudio}
                          options={MATTING_STACK_AUDIO_OPTIONS}
                          disabled={t.running}
                          onChange={(next) => setStackAudio(next as 'keep' | 'mute')}
                        />
                      )}
                      <ui.FieldLabel>{videoMode === 'split' ? 'RGB 编码' : '拼接编码'}</ui.FieldLabel>
                      <AlphaEncodingSelect
                        kind="decompose"
                        value={opaqueEncoding}
                        capabilities={alphaCapabilities}
                        disabled={t.running}
                        onChange={setOpaqueEncoding}
                      />
                      {videoMode === 'split' && (
                        <>
                          <ui.FieldLabel>Alpha 编码</ui.FieldLabel>
                          <AlphaEncodingSelect
                            kind="decompose"
                            value={maskEncoding}
                            capabilities={alphaCapabilities}
                            allowFollowRgb
                            disabled={t.running}
                            onChange={setMaskEncoding}
                          />
                        </>
                      )}
                    </ui.FieldGrid>

                    {videoMode === 'stack' && (
                      <div className="se-alpha-subblock">
                        <div className="se-alpha-inline-head">
                          <ui.FieldLabel>色彩动态范围</ui.FieldLabel>
                          <span className="se-alpha-meta-chip">{resolvedOpaque.effectiveFormat.pixelFormat}</span>
                        </div>
                        {resolvedOpaque.supportsFullRange ? (
                          <SegmentedSwitch
                            compact
                            ariaLabel="抠图拼接色彩动态范围"
                            value={effectiveStackRange}
                            disabled={t.running}
                            onChange={setStackRange}
                            options={[
                              { value: 'tv', label: 'TV 标准 (16–235)' },
                              { value: 'pc', label: 'PC 满量程 (0–255)' },
                            ]}
                          />
                        ) : (
                          <ui.HintLabel>
                            {resolvedOpaque.effectiveFormat.label} 固定输出 TV 范围（{resolvedOpaque.effectiveFormat.pixelFormat}）。
                          </ui.HintLabel>
                        )}
                      </div>
                    )}
                  </>
                )}
              </div>
            </div>
          </ui.ParamGroup>

          <OutputLocationGroup
            presetName={presetName}
            value={output}
            extension={outputPreviewExtension}
            defaultSuffix={outputPreviewSuffix}
            onChange={setOutputField}
            disabled={t.running}
          />
        </>
      }
      actions={
        <ProcessButtons
          running={t.running}
          selectedCount={fl.selectedCount}
          totalCount={fl.totalCount}
          onSelected={() => runBatch(fl.selectedPaths)}
          onAll={() => runBatch(fl.allPaths)}
          onStop={t.cancel}
          onOpenOutput={t.outputPaths.length > 0 ? t.openOutputs : undefined}
          disabled={!modelReady || statusLoading || previewLoading}
          disabledTitle={disabledReason}
        />
      }
      resultHeader={
        <ResultViewProgress
          value={resultView}
          onChange={setResultView}
          progress={t.progress}
          detail={t.detail}
          eta={t.eta}
          pass={t.pass}
          fail={t.fail}
          running={t.running}
        />
      }
      resultTitle={<ResultViewTitle value={resultView} logs={t.logs.length} running={t.running} />}
      result={
        <ResultViewContent
          value={resultView}
          logs={t.logs}
          preview={
            <div className="se-matting-preview-shell">
              <div className="se-matting-preview-toolbar">
                <SegmentedSwitch
                  compact
                  ariaLabel="抠图预览视图"
                  value={previewMode}
                  onChange={setPreviewMode}
                  options={[
                    {
                      value: 'rgba',
                      label: '透明效果',
                      disabled: !hasPreviewImage,
                      title: hasPreviewImage ? '查看透明棋盘格叠加效果' : '请先点击右侧「当前帧试抠」',
                    },
                    {
                      value: 'mask',
                      label: '黑白遮罩',
                      disabled: !hasPreviewImage || !previewResult?.maskPng,
                      title: hasPreviewImage ? '查看 Alpha 黑白遮罩' : '请先点击右侧「当前帧试抠」',
                    },
                    {
                      value: 'original',
                      label: '原图对比',
                    },
                  ]}
                />
                {previewLoading ? (
                  <ui.Button
                    className="se-btn-danger"
                    icon={<IconStop size={14} />}
                    title="停止当前帧试抠"
                    onClick={cancelPreviewFrame}
                  >
                    取消试抠
                  </ui.Button>
                ) : (
                  <ui.Button
                    primary
                    icon={<IconMatting size={14} />}
                    disabled={!canPreviewFrame}
                    title={disabledReason || (!activePath ? '请先在左侧选择图片或视频' : '在当前时间点执行单帧试抠预览')}
                    onClick={() => { void runPreviewFrame(); }}
                  >
                    当前帧试抠
                  </ui.Button>
                )}
              </div>

              {previewError && (
                <div className="se-matting-preview-error">
                  <ui.WarnLabel>{previewError}</ui.WarnLabel>
                </div>
              )}

              <div className="se-matting-preview-body">
                {!activePath ? (
                  <div className="se-player">
                    <div className="se-player-stage se-player-stage-idle">
                      <div className="se-player-overlay" aria-live="polite">
                        <IconMatting size={34} />
                        <span className="se-player-hint">
                          在左侧单击图片或视频以预览或试抠当前帧
                        </span>
                      </div>
                    </div>
                  </div>
                ) : hasPreviewImage && previewMode !== 'original' && previewResult ? (
                  <div className="se-player">
                    <div
                      className={`se-player-stage se-matting-stage ${previewMode === 'rgba' ? 'is-checker' : 'is-mask'}`}
                    >
                      <img
                        className="se-matting-preview-img"
                        src={previewMode === 'mask' ? (previewResult.maskPng || previewResult.rgbaPng) : previewResult.rgbaPng}
                        alt={previewMode === 'mask' ? '黑白遮罩预览' : '透明抠图预览'}
                        draggable={false}
                      />
                    </div>
                    <div className="se-player-controls se-matting-bar">
                      <span className="se-upscale-image-meta" title={activePath}>
                        {activeFilename} · {previewResult.width}×{previewResult.height}
                        {activeIsVideo ? ` @ ${formatTime(previewResult.timeSec)}` : ''}
                      </span>
                      <span
                        className="se-matting-metrics"
                        title={previewResult.metrics.fallbackReason || formatMattingMetricsSummary(previewResult.metrics, { includeNodes: false })}
                      >
                        {formatMattingMetricsSummary(previewResult.metrics, { includeAdapter: false, includeNodes: false })}
                      </span>
                    </div>
                  </div>
                ) : activeIsVideo ? (
                  <VideoPlayerVisibilityProvider active={showNativeVideo}>
                    <VideoPlayer
                      ref={playerRef}
                      src={activeVideo.src}
                      filePath={activeVideo.path}
                      alphaPreview={!!activeVideo.info?.has_alpha}
                      cropEnabled={false}
                      controlsDisabled={t.running || previewLoading}
                      onFrame={(sec) => { currentTimeRef.current = sec; }}
                    />
                  </VideoPlayerVisibilityProvider>
                ) : (
                  <div className="se-player">
                    <div className="se-player-stage">
                      <MattingOriginalImage filePath={activePath} />
                    </div>
                    <div className="se-player-controls se-matting-bar">
                      <span className="se-upscale-image-meta" title={activePath}>{activeFilename}</span>
                      <span className="se-upscale-image-hint">点击上方「当前帧试抠」查看透明效果</span>
                    </div>
                  </div>
                )}
              </div>
            </div>
          }
        />
      }
    />
  );
}
