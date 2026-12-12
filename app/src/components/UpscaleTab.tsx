// Windows 超分辨率工作页 —— 接入共享素材队列、ComfyUI 模型检测/一键安装、Wave 1B 实时进度、文字保护与预览手绘固定文字区
import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import * as ui from './ui';
import VideoPlayer, { type CropRectResult, type VideoPlayerHandle } from './VideoPlayer';
import {
  ProcessButtons,
  ResultViewContent,
  ResultViewProgress,
  ResultViewTitle,
  ToolWorkspace,
  fileLogEvent,
  resolveTaskMediaFiles,
  useActiveMedia,
  useResultView,
  useTaskRunner,
} from './tabs';
import {
  IconCheck,
  IconCropClear,
  IconImport,
  IconLock,
  IconUnlock,
  IconUpdate,
  IconUpscale,
} from './icons';
import {
  DEFAULT_OUTPUT_FORM,
  OutputLocationGroup,
  toOutputSettings,
  type OutputFormState,
} from './OutputSettings';
import { useFileList } from '../lib/fileListContext';
import {
  formatTime,
  mediaPreviewUrl,
  previewFrame,
  readMediaFile,
} from '../lib/ffmpeg';
import {
  isImagePath,
  isVideoPath,
  isVisualMediaPath,
  mediaExtension,
} from '../lib/mediaExtensions';
import {
  evaluateUpscaleTargetReadiness,
  filterUpscaleModelsByKind,
  formatUpscaleProgressDetail,
  normalizeTextRect,
  resolveUpscaleModelSelection,
  subscribeUpscaleProgress,
  upscaleDownload,
  upscaleRun,
  upscaleStatus,
  type UpscaleModelKind,
  type UpscaleModelStatus,
  type UpscaleStatus,
} from '../lib/upscale';

type Box = { x: number; y: number; w: number; h: number };
type DragMode = 'new' | 'move' | 'resize-nw' | 'resize-ne' | 'resize-sw' | 'resize-se';
type DragState = {
  mode: DragMode;
  startX: number;
  startY: number;
  originBox: Box | null;
  offX: number;
  offY: number;
};

const HANDLE_HIT = 12;
const MIN_BOX_PX = 4;

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(value, max));
}

function imageMimeFor(path: string): string {
  switch (mediaExtension(path)) {
    case 'png': return 'image/png';
    case 'jpg':
    case 'jpeg':
    case 'jfif': return 'image/jpeg';
    case 'webp': return 'image/webp';
    case 'gif': return 'image/gif';
    case 'bmp': return 'image/bmp';
    case 'avif': return 'image/avif';
    case 'ico': return 'image/x-icon';
    default: return '';
  }
}

function formatGpuLabel(raw: string): string {
  const cleaned = raw
    .replace(/^cuda:\d+\s+/i, '')
    .replace(/\s*:\s*cudaMalloc\w*$/i, '')
    .replace(/\s*:\s*native$/i, '')
    .replace(/,\s*(\d+(?:\.\d+)?)\s*MiB\b/gi, (_, mib) => {
      const gib = Number(mib) / 1024;
      return Number.isFinite(gib) && gib > 0 ? ` · ${gib.toFixed(1)} GiB` : '';
    })
    .trim();
  return cleaned || raw;
}

function formatVramGiB(bytes: number | null | undefined): string {
  if (typeof bytes !== 'number' || !Number.isFinite(bytes) || bytes <= 0) return '';
  return `${(bytes / (1024 ** 3)).toFixed(1)} GiB 可用`;
}

function formatTextRectStatus(
  rect: readonly number[],
  dims: { width: number; height: number } | null,
): string {
  if (rect.length !== 4) return '未框选';
  if (dims && dims.width > 0 && dims.height > 0) {
    const pw = Math.max(1, Math.round(rect[2] * dims.width));
    const ph = Math.max(1, Math.round(rect[3] * dims.height));
    return `已框选 · ${pw}×${ph}`;
  }
  return '已框选';
}

function computeFitBounds(stageW: number, stageH: number, mediaW: number, mediaH: number): Box | null {
  if (stageW <= 0 || stageH <= 0 || mediaW <= 0 || mediaH <= 0) return null;
  const scale = Math.min(stageW / mediaW, stageH / mediaH);
  const w = mediaW * scale;
  const h = mediaH * scale;
  return { x: (stageW - w) / 2, y: (stageH - h) / 2, w, h };
}

function resizeBox(current: Box, point: { x: number; y: number }, bounds: Box, mode: DragMode): Box {
  const rightBound = bounds.x + bounds.w;
  const bottomBound = bounds.y + bounds.h;
  const hasWest = mode.includes('w');
  const hasNorth = mode.includes('n');
  const anchorX = hasWest ? current.x + current.w : current.x;
  const anchorY = hasNorth ? current.y + current.h : current.y;
  const maxWidth = hasWest ? anchorX - bounds.x : rightBound - anchorX;
  const maxHeight = hasNorth ? anchorY - bounds.y : bottomBound - anchorY;
  const pointerWidth = hasWest
    ? anchorX - clamp(point.x, bounds.x, anchorX)
    : clamp(point.x, anchorX, rightBound) - anchorX;
  const pointerHeight = hasNorth
    ? anchorY - clamp(point.y, bounds.y, anchorY)
    : clamp(point.y, anchorY, bottomBound) - anchorY;
  const w = Math.max(MIN_BOX_PX, Math.min(pointerWidth, maxWidth));
  const h = Math.max(MIN_BOX_PX, Math.min(pointerHeight, maxHeight));
  return {
    x: hasWest ? anchorX - w : anchorX,
    y: hasNorth ? anchorY - h : anchorY,
    w,
    h,
  };
}

function UpscaleImagePreview({
  filePath,
  rect,
  locked,
  disabled,
  onRectChange,
  onDimensionsChange,
}: {
  filePath: string;
  rect: number[];
  locked: boolean;
  disabled: boolean;
  onRectChange: (next: number[]) => void;
  onDimensionsChange?: (dims: { width: number; height: number } | null) => void;
}) {
  const stageRef = useRef<HTMLDivElement>(null);
  const blobUrlRef = useRef<string | null>(null);
  const loadTokenRef = useRef(0);
  const dragRef = useRef<DragState | null>(null);
  const draftBoxRef = useRef<Box | null>(null);
  const [src, setSrc] = useState('');
  const [fallbackStage, setFallbackStage] = useState<'asset' | 'blob' | 'ffmpeg' | 'failed'>('asset');
  const [natural, setNatural] = useState<{ width: number; height: number } | null>(null);
  const [stageSize, setStageSize] = useState<{ width: number; height: number }>({ width: 0, height: 0 });
  const [draftBox, setDraftBoxState] = useState<Box | null>(null);
  const setDraftBox = useCallback((next: Box | null) => {
    draftBoxRef.current = next;
    setDraftBoxState(next);
  }, []);
  const [cursor, setCursor] = useState<React.CSSProperties['cursor']>('default');
  const [error, setError] = useState<string | null>(null);

  const isScaledFallback = fallbackStage === 'ffmpeg';

  const revokeBlob = useCallback(() => {
    if (blobUrlRef.current) {
      URL.revokeObjectURL(blobUrlRef.current);
      blobUrlRef.current = null;
    }
  }, []);

  useEffect(() => {
    const token = ++loadTokenRef.current;
    revokeBlob();
    setNatural(null);
    onDimensionsChange?.(null);
    setError(null);
    setDraftBox(null);
    if (!filePath) {
      setSrc('');
      setFallbackStage('asset');
      return undefined;
    }
    const directUrl = mediaPreviewUrl(filePath);
    if (directUrl) {
      setFallbackStage('asset');
      setSrc(directUrl);
    } else {
      setFallbackStage('blob');
      void readMediaFile(filePath)
        .then((bytes) => {
          if (token !== loadTokenRef.current) return;
          const copy = new Uint8Array(bytes.byteLength);
          copy.set(bytes);
          const url = URL.createObjectURL(new Blob([copy.buffer], { type: imageMimeFor(filePath) }));
          revokeBlob();
          blobUrlRef.current = url;
          setSrc(url);
        })
        .catch(() => {
          if (token !== loadTokenRef.current) return;
          setFallbackStage('failed');
          setError('无法加载图片预览（仍可超分）');
        });
    }
    return () => {
      loadTokenRef.current += 1;
      revokeBlob();
    };
  }, [filePath, onDimensionsChange, revokeBlob, setDraftBox]);

  useLayoutEffect(() => {
    const stage = stageRef.current;
    if (!stage) return undefined;
    const measure = () => {
      setStageSize({ width: stage.clientWidth, height: stage.clientHeight });
    };
    const observer = new ResizeObserver(measure);
    observer.observe(stage);
    measure();
    return () => observer.disconnect();
  }, []);

  const loadFfmpegFallback = async (token: number) => {
    try {
      const bytes = await previewFrame(filePath, 0, 1280);
      if (token !== loadTokenRef.current) return;
      const copy = new Uint8Array(bytes.byteLength);
      copy.set(bytes);
      const url = URL.createObjectURL(new Blob([copy.buffer], { type: 'image/jpeg' }));
      revokeBlob();
      blobUrlRef.current = url;
      setSrc(url);
    } catch {
      if (token !== loadTokenRef.current) return;
      setFallbackStage('failed');
      setError('无法解码图片预览（仍可超分）');
    }
  };

  const handleImageError = () => {
    const token = loadTokenRef.current;
    if (fallbackStage === 'asset') {
      setFallbackStage('blob');
      void readMediaFile(filePath)
        .then((bytes) => {
          if (token !== loadTokenRef.current) return;
          const copy = new Uint8Array(bytes.byteLength);
          copy.set(bytes);
          const url = URL.createObjectURL(new Blob([copy.buffer], { type: imageMimeFor(filePath) }));
          revokeBlob();
          blobUrlRef.current = url;
          setSrc(url);
        })
        .catch(() => {
          if (token !== loadTokenRef.current) return;
          setFallbackStage('ffmpeg');
          void loadFfmpegFallback(token);
        });
      return;
    }
    if (fallbackStage === 'blob') {
      setFallbackStage('ffmpeg');
      void loadFfmpegFallback(token);
      return;
    }
    setFallbackStage('failed');
    setError('无法解码图片预览（仍可超分）');
  };

  const bounds = useMemo(
    () => (natural ? computeFitBounds(stageSize.width, stageSize.height, natural.width, natural.height) : null),
    [natural, stageSize.height, stageSize.width],
  );

  const visibleBox = useMemo<Box | null>(() => {
    if (draftBox) return draftBox;
    if (!bounds || rect.length !== 4) return null;
    return {
      x: bounds.x + rect[0] * bounds.w,
      y: bounds.y + rect[1] * bounds.h,
      w: rect[2] * bounds.w,
      h: rect[3] * bounds.h,
    };
  }, [bounds, draftBox, rect]);

  const canEdit = Boolean(bounds && !locked && !disabled);

  const getStagePoint = (event: React.PointerEvent, clampOutside: boolean) => {
    const stage = stageRef.current;
    if (!stage || !bounds) return null;
    const domRect = stage.getBoundingClientRect();
    const rawX = event.clientX - domRect.left;
    const rawY = event.clientY - domRect.top;
    if (!clampOutside && (
      rawX < bounds.x || rawX > bounds.x + bounds.w
      || rawY < bounds.y || rawY > bounds.y + bounds.h
    )) {
      return null;
    }
    return {
      x: clamp(rawX, bounds.x, bounds.x + bounds.w),
      y: clamp(rawY, bounds.y, bounds.y + bounds.h),
    };
  };

  const hitModeForPoint = (point: { x: number; y: number }, box: Box | null): DragMode => {
    if (box && box.w > 0 && box.h > 0) {
      const corners: [DragMode, number, number][] = [
        ['resize-nw', box.x, box.y],
        ['resize-ne', box.x + box.w, box.y],
        ['resize-sw', box.x, box.y + box.h],
        ['resize-se', box.x + box.w, box.y + box.h],
      ];
      for (const [mode, cx, cy] of corners) {
        if (Math.abs(point.x - cx) <= HANDLE_HIT && Math.abs(point.y - cy) <= HANDLE_HIT) {
          return mode;
        }
      }
      if (point.x >= box.x && point.x <= box.x + box.w && point.y >= box.y && point.y <= box.y + box.h) {
        return 'move';
      }
    }
    return 'new';
  };

  const commitBox = (box: Box | null) => {
    if (!bounds || !box || box.w < MIN_BOX_PX || box.h < MIN_BOX_PX) {
      onRectChange([]);
      return;
    }
    onRectChange(normalizeTextRect([
      (box.x - bounds.x) / bounds.w,
      (box.y - bounds.y) / bounds.h,
      box.w / bounds.w,
      box.h / bounds.h,
    ]));
  };

  const onPointerDown = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || !canEdit || !bounds) return;
    const point = getStagePoint(event, false);
    if (!point) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    const mode = hitModeForPoint(point, visibleBox);
    dragRef.current = {
      mode,
      startX: point.x,
      startY: point.y,
      originBox: visibleBox,
      offX: visibleBox ? point.x - visibleBox.x : 0,
      offY: visibleBox ? point.y - visibleBox.y : 0,
    };
    if (mode === 'new') {
      setDraftBox({ x: point.x, y: point.y, w: 0, h: 0 });
    } else if (visibleBox) {
      setDraftBox(visibleBox);
    }
  };

  const onPointerMove = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!canEdit || !bounds) {
      setCursor('default');
      return;
    }
    const drag = dragRef.current;
    const point = getStagePoint(event, drag !== null);
    if (!point) {
      setCursor('default');
      return;
    }
    if (!drag) {
      const hover = hitModeForPoint(point, visibleBox);
      if (hover === 'move') setCursor('move');
      else if (hover === 'resize-nw' || hover === 'resize-se') setCursor('nwse-resize');
      else if (hover === 'resize-ne' || hover === 'resize-sw') setCursor('nesw-resize');
      else setCursor('crosshair');
      return;
    }

    if (drag.mode === 'new') {
      const left = Math.min(drag.startX, point.x);
      const top = Math.min(drag.startY, point.y);
      setDraftBox({
        x: left,
        y: top,
        w: Math.abs(point.x - drag.startX),
        h: Math.abs(point.y - drag.startY),
      });
      return;
    }
    if (drag.mode === 'move' && drag.originBox) {
      const maxX = bounds.x + bounds.w - drag.originBox.w;
      const maxY = bounds.y + bounds.h - drag.originBox.h;
      setDraftBox({
        ...drag.originBox,
        x: clamp(point.x - drag.offX, bounds.x, maxX),
        y: clamp(point.y - drag.offY, bounds.y, maxY),
      });
      return;
    }
    if (drag.originBox) {
      setDraftBox(resizeBox(drag.originBox, point, bounds, drag.mode));
    }
  };

  const onPointerUp = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
    if (!dragRef.current) return;
    const finalBox = draftBoxRef.current;
    dragRef.current = null;
    setDraftBox(null);
    commitBox(finalBox);
  };

  const filename = filePath.split(/[/\\]/).filter(Boolean).pop() || filePath;
  const boxPixelLabel = useMemo(() => {
    if (!visibleBox || !bounds || !natural || visibleBox.w <= 0 || visibleBox.h <= 0) return '';
    if (isScaledFallback) {
      return `${Math.round((visibleBox.w / bounds.w) * 100)}%×${Math.round((visibleBox.h / bounds.h) * 100)}%`;
    }
    const pw = Math.round((visibleBox.w / bounds.w) * natural.width);
    const ph = Math.round((visibleBox.h / bounds.h) * natural.height);
    return `${pw}×${ph}`;
  }, [bounds, isScaledFallback, natural, visibleBox]);

  return (
    <div className="se-player">
      <div
        ref={stageRef}
        className={`se-player-stage se-upscale-image-stage${!natural ? ' se-player-stage-idle' : ''}`}
        style={{ cursor }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
      >
        {src && fallbackStage !== 'failed' && (
          <img
            className="se-upscale-preview-img"
            src={src}
            alt={filename}
            draggable={false}
            onLoad={(event) => {
              const img = event.currentTarget;
              const dims = { width: img.naturalWidth, height: img.naturalHeight };
              setNatural(dims);
              setError(null);
              // 回退预览经 FFmpeg 缩放到 <= 1280px，不能误报为原图分辨率
              onDimensionsChange?.(isScaledFallback ? null : dims);
            }}
            onError={handleImageError}
          />
        )}
        {visibleBox && visibleBox.w > 0 && visibleBox.h > 0 && (
          <div
            className={`se-crop-box${locked || disabled ? ' locked' : ''}`}
            style={{
              left: visibleBox.x,
              top: visibleBox.y,
              width: visibleBox.w,
              height: visibleBox.h,
            }}
          >
            <span className="se-crop-label">
              文字保护 {boxPixelLabel || `${Math.round(visibleBox.w)}×${Math.round(visibleBox.h)}`}
            </span>
            {!locked && !disabled && (
              <>
                <span className="se-crop-handle nw" />
                <span className="se-crop-handle ne" />
                <span className="se-crop-handle sw" />
                <span className="se-crop-handle se" />
              </>
            )}
          </div>
        )}
        {!natural && (
          <div className="se-player-overlay" aria-live="polite">
            <IconUpscale size={34} />
            <span className="se-player-hint">{error || '正在加载图片预览...'}</span>
          </div>
        )}
      </div>
      <div className="se-player-controls se-upscale-image-bar">
        <span className="se-upscale-image-meta" title={filePath}>
          {filename}
          {natural
            ? (isScaledFallback
              ? ' · 缩略预览（超分仍按原图 2× 处理）'
              : ` · ${natural.width}×${natural.height} → ${natural.width * 2}×${natural.height * 2}`)
            : ''}
        </span>
        <span className="se-upscale-image-hint">
          {locked
            ? (rect.length === 4 ? '文字区域已锁定' : '区域已锁定')
            : rect.length === 4
              ? (boxPixelLabel ? `文字区域 ${boxPixelLabel}` : '已框选文字区域')
              : '拖拽框选固定文字区域'}
        </span>
      </div>
    </div>
  );
}

export function UpscaleTab() {
  const fl = useFileList();
  const t = useTaskRunner();
  const playerRef = useRef<VideoPlayerHandle>(null);
  const activeVideo = useActiveMedia(fl.activePath, true);
  const [resultView, setResultView] = useResultView(t.running);

  const [status, setStatus] = useState<UpscaleStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState(false);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [downloadingModel, setDownloadingModel] = useState<string | null>(null);

  const [imageModel, setImageModel] = useState('');
  const [videoModel, setVideoModel] = useState('');
  const userPickedImageModelRef = useRef(false);
  const userPickedVideoModelRef = useRef(false);
  const [output, setOutput] = useState<OutputFormState>(() => ({ ...DEFAULT_OUTPUT_FORM }));
  const setOutputField = useCallback((key: keyof OutputFormState, value: string) => {
    setOutput((current) => ({ ...current, [key]: value }));
  }, []);
  const [autoText, setAutoText] = useState(true);
  // 按文件路径隔离手绘固定文字区，避免切换文件/图片↔视频时互相串台或被播放器重置覆盖
  const [textRectsByPath, setTextRectsByPath] = useState<Record<string, number[]>>({});
  const [applyRectToBatch, setApplyRectToBatch] = useState(false);
  const [rectLocked, setRectLocked] = useState(false);
  const [imageDims, setImageDims] = useState<{ width: number; height: number } | null>(null);

  const activePath = fl.activePath ?? '';
  const activePathRef = useRef(activePath);
  const prevVideoPathRef = useRef('');
  useEffect(() => {
    activePathRef.current = activePath;
    // 切换文件后若新文件未框选，自动解除锁定避免卡在锁定态
    setRectLocked(false);
  }, [activePath]);

  const textRect = useMemo(
    () => (activePath ? (textRectsByPath[activePath] ?? []) : []),
    [activePath, textRectsByPath],
  );

  const setActiveTextRect = useCallback((next: number[]) => {
    const key = activePathRef.current;
    if (!key) return;
    const normalized = normalizeTextRect(next);
    setTextRectsByPath((prev) => {
      if (normalized.length === 0) {
        if (!(key in prev)) return prev;
        const copy = { ...prev };
        delete copy[key];
        return copy;
      }
      return { ...prev, [key]: normalized };
    });
    if (normalized.length === 0) {
      setRectLocked(false);
    }
  }, []);

  const activeIsImage = Boolean(activePath && isImagePath(activePath));
  const activeIsVideo = Boolean(activePath && isVideoPath(activePath));
  const activeMediaDims = useMemo(() => {
    if (activeIsImage) return imageDims;
    if (activeIsVideo && activeVideo.info && activeVideo.info.width > 0 && activeVideo.info.height > 0) {
      return { width: activeVideo.info.width, height: activeVideo.info.height };
    }
    return null;
  }, [activeIsImage, activeIsVideo, activeVideo.info, imageDims]);

  const previewKind: UpscaleModelKind = useMemo(() => {
    if (activeIsVideo) return 'video';
    if (activeIsImage) return 'image';
    const fallbackPath = fl.selectedPaths.find(isVisualMediaPath) ?? fl.allPaths.find(isVisualMediaPath);
    if (fallbackPath && isVideoPath(fallbackPath)) return 'video';
    if (fallbackPath && isImagePath(fallbackPath)) return 'image';
    if (!imageModel && videoModel) return 'video';
    return 'image';
  }, [activeIsImage, activeIsVideo, fl.allPaths, fl.selectedPaths, imageModel, videoModel]);

  const outputPreviewExtension = previewKind === 'video' ? 'mkv' : 'png';
  const outputPreviewModelId = previewKind === 'video' ? videoModel : imageModel;
  const outputPreviewSuffix = outputPreviewModelId ? `_${outputPreviewModelId}_2x` : '_2x';

  const refreshStatus = useCallback(async () => {
    setStatusLoading(true);
    setStatusError(null);
    try {
      const next = await upscaleStatus('');
      setStatus(next);
      setImageModel((current) => resolveUpscaleModelSelection(
        next.models,
        'image',
        current,
        userPickedImageModelRef.current,
      ));
      setVideoModel((current) => resolveUpscaleModelSelection(
        next.models,
        'video',
        current,
        userPickedVideoModelRef.current,
      ));
    } catch (error: any) {
      const message = String(error?.message || error || '无法检测超分环境');
      setStatusError(message);
      setStatus(null);
      setImageModel('');
      setVideoModel('');
    } finally {
      setStatusLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  const connected = Boolean(!statusError && status && status.connected !== false);
  const connectionMessage = statusError || (status && status.connected === false ? (status.reason || '请先启动本机 ComfyUI，监听 127.0.0.1:8000 或 8188') : null);

  const models = status?.models ?? [];
  const modelMap = useMemo(
    () => new Map<string, UpscaleModelStatus>(models.map((item) => [item.id, item])),
    [models],
  );
  const imageModels = useMemo(
    () => filterUpscaleModelsByKind(models, 'image'),
    [models],
  );
  const videoModels = useMemo(
    () => filterUpscaleModelsByKind(models, 'video'),
    [models],
  );
  const selectedImageModelInfo = useMemo(
    () => (imageModel ? imageModels.find((item) => item.id === imageModel) ?? null : null),
    [imageModel, imageModels],
  );
  const selectedVideoModelInfo = useMemo(
    () => (videoModel ? videoModels.find((item) => item.id === videoModel) ?? null : null),
    [videoModel, videoModels],
  );
  const hasAnyReadyModel = useMemo(
    () => connected && models.some((item) => item.compatible && item.installed),
    [connected, models],
  );

  // 严格按选中 / 全部目标队列包含的实际媒体类型判定就绪态，杜绝“图就绪却放行视频”
  const selectedReadiness = useMemo(
    () => evaluateUpscaleTargetReadiness({
      status,
      statusLoading,
      statusError,
      selectedImageModel: selectedImageModelInfo,
      selectedVideoModel: selectedVideoModelInfo,
      targetPaths: fl.selectedPaths,
      autoText,
    }),
    [autoText, fl.selectedPaths, selectedImageModelInfo, selectedVideoModelInfo, status, statusError, statusLoading],
  );
  const allReadiness = useMemo(
    () => evaluateUpscaleTargetReadiness({
      status,
      statusLoading,
      statusError,
      selectedImageModel: selectedImageModelInfo,
      selectedVideoModel: selectedVideoModelInfo,
      targetPaths: fl.allPaths,
      autoText,
    }),
    [autoText, fl.allPaths, selectedImageModelInfo, selectedVideoModelInfo, status, statusError, statusLoading],
  );

  const installModel = (modelId: string, label: string, kind?: UpscaleModelKind) => {
    if (t.running || !connected) return;
    if (kind === 'image') {
      userPickedImageModelRef.current = true;
      setImageModel(modelId);
    } else if (kind === 'video') {
      userPickedVideoModelRef.current = true;
      setVideoModel(modelId);
    }
    setResultView('logs');
    void t.start(async () => {
      setDownloadingModel(modelId);
      const unlisten = await subscribeUpscaleProgress((event) => {
        if (t.isCancelled()) return;
        if (event.operation !== 'download' || event.model !== modelId) return;
        if (typeof event.percent === 'number' && Number.isFinite(event.percent)) {
          t.setProgress(Math.round(event.percent));
        }
        t.setDetail(formatUpscaleProgressDetail(event, `下载 ${label}`));
      });
      try {
        t.setDetail(`正在下载 ${label}...`);
        t.setProgress(0);
        t.appendLog(`开始下载超分模型：${label} (${modelId})`);
        if (status?.modelDir) {
          t.appendLog(`目标模型目录：${status.modelDir}`);
        }
        await upscaleDownload(status?.modelDir ?? '', modelId);
        if (t.isCancelled()) return;
        t.setProgress(100);
        t.setPass(1);
        t.appendLog(`[PASS] 模型 ${label} 安装完成`);
      } finally {
        unlisten();
        setDownloadingModel(null);
        await refreshStatus();
      }
    });
  };

  const handleVideoCropChange = useCallback((crop: CropRectResult) => {
    const currentPath = activePathRef.current;
    // VideoPlayer 切换视频源时会自动派发一次 {0,0,0,0} 清空事件，忽略这次切换噪声避免覆盖已保存的框
    if (crop.w <= 0 || crop.h <= 0) {
      if (prevVideoPathRef.current !== currentPath) {
        prevVideoPathRef.current = currentPath;
        return;
      }
      setActiveTextRect([]);
      return;
    }
    prevVideoPathRef.current = currentPath;
    const dims = playerRef.current?.getMediaDimensions() ?? (
      activeVideo.info && activeVideo.info.width > 0 && activeVideo.info.height > 0
        ? { width: activeVideo.info.width, height: activeVideo.info.height }
        : null
    );
    if (!dims || dims.width <= 0 || dims.height <= 0) return;
    setActiveTextRect(normalizeTextRect([
      crop.x / dims.width,
      crop.y / dims.height,
      crop.w / dims.width,
      crop.h / dims.height,
    ]));
  }, [activeVideo.info, setActiveTextRect]);

  const clearTextRect = () => {
    setActiveTextRect([]);
    setRectLocked(false);
    playerRef.current?.clearCrop();
  };

  const runBatch = (targets: string[]) => {
    const rectSnapshot = { ...textRectsByPath };
    const sharedBatchRect = applyRectToBatch ? normalizeTextRect(textRect) : [];
    const selectedImageModel = imageModel;
    const selectedVideoModel = videoModel;
    const resolvedModelDir = status?.modelDir ?? '';
    const outputSettings = toOutputSettings(output);
    const protectText = autoText;
    const snapshotModelMap = new Map(modelMap);
    const snapshotImageModels = [...imageModels];
    const snapshotVideoModels = [...videoModels];

    void t.start(async () => {
      const files = await resolveTaskMediaFiles(
        fl.resolveLeafPaths,
        targets,
        isVisualMediaPath,
        t.appendLog,
      );
      if (files.length === 0) return;

      let ok = 0;
      let bad = 0;
      const outputs: string[] = [];
      let activeIndex = 0;
      let activePrefix = '';

      const unlisten = await subscribeUpscaleProgress((event) => {
        if (t.isCancelled()) return;
        if (event.operation !== 'run') return;
        const pct = typeof event.percent === 'number' && Number.isFinite(event.percent)
          ? Math.max(0, Math.min(100, event.percent))
          : 0;
        const overall = Math.round(((activeIndex + pct / 100) / files.length) * 100);
        t.setProgress(Math.min(99, overall));
        if (activePrefix) {
          t.setDetail(formatUpscaleProgressDetail(event, activePrefix));
        }
      });

      try {
        for (let i = 0; i < files.length; i += 1) {
          if (t.isCancelled()) break;
          activeIndex = i;
          const file = files[i];
          const isVideo = isVideoPath(file);
          const kindLabel = isVideo ? '视频' : '图片';
          const modelId = isVideo ? selectedVideoModel : selectedImageModel;
          const modelInfo = modelId ? snapshotModelMap.get(modelId) : undefined;
          const modelLabel = modelInfo?.label || modelId || `${kindLabel}模型`;
          const fileName = file.split(/[/\\]/).pop() || file;
          activePrefix = `(${i + 1}/${files.length}) ${modelLabel} · ${fileName}`;

          t.appendLog(fileLogEvent('file_start', file, i, files.length, 'normal', `使用 ${modelLabel} 超分`));
          t.setDetail(activePrefix);
          t.setProgress(Math.round((i / files.length) * 100));

          if (!modelInfo) {
            const kindModels = isVideo ? snapshotVideoModels : snapshotImageModels;
            const reason = kindModels.find((m) => !m.compatible && m.reason)?.reason
              || `当前没有可用的${kindLabel}超分模型`;
            bad += 1;
            t.setFail(bad);
            t.appendLog(`[FAIL] ${file}: ${kindLabel}超分模型不可用（${reason}）`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '模型不可用'));
            continue;
          }
          if (!modelInfo.compatible) {
            const reason = modelInfo.reason || '当前环境不支持该模型';
            bad += 1;
            t.setFail(bad);
            t.appendLog(`[FAIL] ${file}: ${modelLabel} 不可用（${reason}）`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '模型不可用'));
            continue;
          }
          if (!modelInfo.installed) {
            bad += 1;
            t.setFail(bad);
            t.appendLog(`[FAIL] ${file}: 请先一键安装 ${modelLabel}`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '模型未安装'));
            continue;
          }

          const fileRect = normalizeTextRect(rectSnapshot[file] ?? sharedBatchRect);
          try {
            const outputPath = await upscaleRun({
              modelDir: resolvedModelDir,
              model: modelInfo.id,
              input: file,
              output: outputSettings,
              autoText: protectText,
              rect: fileRect,
            });
            if (t.isCancelled()) break;
            ok += 1;
            t.setPass(ok);
            outputs.push(outputPath);
            t.appendLog(`[PASS] ${outputPath}`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'pass', '超分完成'));
          } catch (error: any) {
            if (t.isCancelled()) break;
            bad += 1;
            t.setFail(bad);
            t.appendLog(`[FAIL] ${file}: ${error?.message || error}`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '超分失败'));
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

  const renderModelSelector = (
    kind: UpscaleModelKind,
    label: string,
    list: readonly UpscaleModelStatus[],
    selectedModel: UpscaleModelStatus | null,
    onSelect: (modelId: string) => void,
  ) => {
    const options: ui.ComboBoxOption[] = list.map((model) => {
      const isDownloading = downloadingModel === model.id;
      const statusTag = isDownloading
        ? '安装中'
        : !model.compatible
          ? '不可用'
          : model.installed
            ? '已安装'
            : '可安装';
      return {
        label: model.label,
        value: model.id,
        tags: [statusTag],
        disabled: !model.compatible,
        description: !model.compatible && model.reason ? model.reason : undefined,
      };
    });
    const incompatibleModels = connected
      ? list.filter((model) => !model.compatible && model.reason)
      : [];
    const isDownloadingSelected = Boolean(selectedModel && downloadingModel === selectedModel.id);
    const canInstallSelected = Boolean(
      connected && selectedModel && selectedModel.compatible && !selectedModel.installed,
    );
    const placeholder = statusLoading && !status
      ? '正在检测模型...'
      : !connected
        ? '连接 ComfyUI 后可选'
        : list.length === 0
          ? '暂无模型'
          : '暂无可用模型';

    return (
      <div className="se-upscale-model-field" key={kind}>
        <ui.FieldGrid tight>
          <ui.FieldLabel>{label}</ui.FieldLabel>
          <ui.ComboBox
            value={selectedModel?.id ?? ''}
            options={options}
            onChange={(next) => onSelect(String(next))}
            disabled={t.running || !connected || list.length === 0}
            placeholder={placeholder}
          />
        </ui.FieldGrid>

        {canInstallSelected && selectedModel && (
          <div className="se-upscale-model-action-row">
            <span className="se-upscale-model-action-note">
              {isDownloadingSelected ? '正在下载并校验权重...' : '该模型尚未安装'}
            </span>
            <ui.Button
              icon={<IconImport size={14} />}
              disabled={t.running || statusLoading}
              onClick={() => installModel(selectedModel.id, selectedModel.label, selectedModel.kind)}
            >
              {isDownloadingSelected ? '安装中...' : '一键安装'}
            </ui.Button>
          </div>
        )}

        {!selectedModel && incompatibleModels.length > 0 && (
          <div className="se-upscale-model-reason" role="status">
            {incompatibleModels.map((model) => (
              <div key={model.id}>{`${model.label}：${model.reason}`}</div>
            ))}
          </div>
        )}
      </div>
    );
  };

  const envTone = statusLoading
    ? 'running'
    : !connected
      ? 'error'
      : hasAnyReadyModel
        ? 'success'
        : models.some((m) => m.compatible)
          ? 'warning'
          : 'error';
  const envBadgeText = statusLoading
    ? '检测中'
    : !connected
      ? '未连接'
      : hasAnyReadyModel
        ? '已就绪'
        : models.some((m) => m.compatible)
          ? '待安装'
          : '环境受限';

  const textModelState = status?.textModel?.state ?? (connected ? 'missing' : 'unknown');
  const textModelReady = Boolean(status?.textModel?.ready);
  const isDownloadingText = downloadingModel === 'text';
  const vramLabel = formatVramGiB(status?.vramFree);
  const canLockRect = textRect.length === 4 && !t.running;

  return (
    <ToolWorkspace
      taskFailure={t.error ? { message: t.error, logs: t.logs, onClose: t.clearError } : undefined}
      params={
        <>
          <ui.ParamGroup
            title="运行环境"
            aside={(
              <div className="se-upscale-env-aside">
                {envTone === 'success' ? (
                  <span
                    className="se-upscale-env-ready"
                    role="img"
                    aria-label="已就绪"
                    title="已就绪"
                  >
                    <IconCheck size={14} />
                  </span>
                ) : (
                  <ui.StatusBadge text={envBadgeText} tone={envTone} />
                )}
                <ui.Button
                  className="se-icon-btn"
                  icon={<IconUpdate size={14} />}
                  title="重新检测运行环境"
                  ariaLabel="重新检测运行环境"
                  disabled={statusLoading || t.running}
                  onClick={() => { void refreshStatus(); }}
                />
              </div>
            )}
          >
            {connectionMessage ? (
              <div className="se-option-stack">
                <ui.WarnLabel>{connectionMessage}</ui.WarnLabel>
                {status?.gpu && (
                  <ui.FieldGrid tight>
                    <ui.FieldLabel>本机显卡</ui.FieldLabel>
                    <span className="se-upscale-env-val" title={status.gpu}>
                      {formatGpuLabel(status.gpu)}
                    </span>
                  </ui.FieldGrid>
                )}
              </div>
            ) : (
              <ui.FieldGrid tight>
                <ui.FieldLabel>推理设备</ui.FieldLabel>
                <span className="se-upscale-env-val" title={status?.gpu || ''}>
                  {statusLoading && !status
                    ? '正在检测...'
                    : (status?.gpu
                      ? `${formatGpuLabel(status.gpu)}${vramLabel ? ` · ${vramLabel}` : ''}`
                      : '未检测到设备')}
                </span>
                <ui.FieldLabel>模型目录</ui.FieldLabel>
                <span className="se-upscale-env-val is-mono" title={status?.modelDir || ''}>
                  {statusLoading && !status ? '—' : (status?.modelDir || '未检测到目录')}
                </span>
              </ui.FieldGrid>
            )}
          </ui.ParamGroup>

          {activeIsImage && imageDims && (
            <ui.VideoInfo>
              图片 · {imageDims.width}×{imageDims.height} → {imageDims.width * 2}×{imageDims.height * 2}
            </ui.VideoInfo>
          )}
          {activeIsVideo && activeVideo.info && (
            <ui.VideoInfo>
              视频 · {activeVideo.info.width}×{activeVideo.info.height} → {activeVideo.info.width * 2}×{activeVideo.info.height * 2} · {activeVideo.info.fps.toFixed(2)}fps · {formatTime(activeVideo.info.duration)}
            </ui.VideoInfo>
          )}

          <ui.ParamGroup title="超分模型">
            <div className="se-upscale-model-picker-list">
              {renderModelSelector(
                'image',
                '图片模型',
                imageModels,
                selectedImageModelInfo,
                (next) => {
                  userPickedImageModelRef.current = true;
                  setImageModel(next);
                },
              )}
              {renderModelSelector(
                'video',
                '视频模型',
                videoModels,
                selectedVideoModelInfo,
                (next) => {
                  userPickedVideoModelRef.current = true;
                  setVideoModel(next);
                },
              )}
            </div>
          </ui.ParamGroup>

          <ui.ParamGroup title="文字保护">
            <div className="se-option-stack">
              <ui.Checkbox checked={autoText} disabled={t.running} onChange={setAutoText}>
                自动文字保护（PP-OCRv3）
              </ui.Checkbox>
              <div className="se-upscale-text-model-row">
                <span className="se-upscale-text-model-label">
                  文字检测模型
                </span>
                <div className="se-upscale-text-model-status">
                  {textModelReady ? (
                    <span className="se-upscale-text-ready">
                      <IconCheck size={13} />
                      已就绪
                    </span>
                  ) : textModelState === 'missing' ? (
                    <>
                      <span className="se-upscale-text-missing">未安装 (2.4 MB)</span>
                      {connected && (
                        <ui.Button
                          icon={<IconImport size={13} />}
                          disabled={t.running || statusLoading}
                          onClick={() => installModel('text', 'PP-OCRv3 文字检测模型')}
                        >
                          {isDownloadingText ? '下载中...' : '下载'}
                        </ui.Button>
                      )}
                    </>
                  ) : (
                    <span className="se-upscale-text-unknown">未连接检测</span>
                  )}
                </div>
              </div>
            </div>
            <div className="se-upscale-rect-box">
              <div className="se-upscale-rect-head">
                <ui.FieldLabel>固定文字区域</ui.FieldLabel>
                <span className={`se-upscale-rect-val${textRect.length === 4 ? ' is-set' : ''}`}>
                  {formatTextRectStatus(textRect, activeMediaDims)}
                </span>
              </div>
              <ui.HintLabel>
                在右侧预览框选字幕、角标或水印区域；切换素材时各自独立保存。
              </ui.HintLabel>
              {textRect.length === 4 && (
                <ui.Checkbox
                  checked={applyRectToBatch}
                  disabled={t.running}
                  onChange={setApplyRectToBatch}
                >
                  将该固定区域套用到批量未框选素材
                </ui.Checkbox>
              )}
              <div className="se-crop-actions">
                <ui.Button
                  className={rectLocked && canLockRect ? 'is-toggle-active' : undefined}
                  icon={rectLocked ? <IconUnlock size={15} /> : <IconLock size={15} />}
                  disabled={!canLockRect}
                  title={textRect.length === 0 ? '请先在右侧预览框选固定文字区域' : undefined}
                  onClick={() => setRectLocked((locked) => !locked)}
                >
                  {rectLocked ? '解锁区域' : '锁定区域'}
                </ui.Button>
                <ui.Button
                  disabled={t.running || textRect.length === 0}
                  icon={<IconCropClear size={15} />}
                  onClick={clearTextRect}
                >
                  清除区域
                </ui.Button>
              </div>
            </div>
          </ui.ParamGroup>

          <OutputLocationGroup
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
          selectedDisabled={!selectedReadiness.ready}
          selectedTitle={selectedReadiness.reason}
          allDisabled={!allReadiness.ready}
          allTitle={allReadiness.reason}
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
            activeIsImage && activePath ? (
              <UpscaleImagePreview
                filePath={activePath}
                rect={textRect}
                locked={rectLocked}
                disabled={t.running}
                onRectChange={setActiveTextRect}
                onDimensionsChange={setImageDims}
              />
            ) : activeIsVideo ? (
              <VideoPlayer
                ref={playerRef}
                src={activeVideo.src}
                filePath={activeVideo.path}
                alphaPreview={!!activeVideo.info?.has_alpha}
                cropEnabled
                cropLocked={rectLocked}
                controlsDisabled={t.running}
                onCropChange={handleVideoCropChange}
              />
            ) : (
              <div className="se-player">
                <div className="se-player-stage se-player-stage-idle">
                  <div className="se-player-overlay" aria-live="polite">
                    <IconUpscale size={34} />
                    <span className="se-player-hint">
                      在左侧单击图片或视频以预览
                    </span>
                  </div>
                </div>
              </div>
            )
          }
        />
      }
    />
  );
}
