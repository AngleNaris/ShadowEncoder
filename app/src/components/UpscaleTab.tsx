// Windows 超分辨率工作页 —— 接入共享素材队列、本地模型检测与安装、 实时进度、文字保护与预览手绘固定文字区
import { mediaPanels } from '../lib/desktopBindings';
import React, { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import * as ui from './ui';
import { PresetManager, imageOptionFields } from './presetSystem';
import { SegmentedSwitch } from './AlphaControls';
import VideoPlayer, { type CropRectResult, type VideoPlayerHandle } from './VideoPlayer';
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
import {
  IconCheck,
  IconCropClear,
  IconImport,
  IconLock,
  IconUnlock,
  IconModels,
  IconUpdate,
  IconUpscale,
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
  imageOptions,
  formatUpscaleProgressDetail,
  normalizeTextRect,
  resolveUpscaleModelSelection,
  subscribeUpscaleProgress,
  upscaleDownload,
  upscaleFactor,
  upscaleSuffix,
  upscaleRun,
  upscaleResult,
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

type ViewMode = 'original' | 'split' | 'result';

function ImageCompare({ source, output, split, bounds, onSize }: {
  onSize: (size: string) => void;
  source: string; output: string; split: boolean; bounds: Box;
}) {
  const stage = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; divider: boolean } | null>(null);
  const [cut, setCut] = useState(50);
  const [loaded, setLoaded] = useState<'pending' | 'ready' | 'error'>('pending');
  const [view, setView] = useState({ zoom: 1, x: 0, y: 0 });
  const { w, h } = bounds;
  const limit = useCallback((zoom: number, x: number, y: number) => {
    const box = stage.current!;
    const dx = Math.max(0, (w * zoom - box.clientWidth) / 2);
    const dy = Math.max(0, (h * zoom - box.clientHeight) / 2);
    return { zoom, x: clamp(x, -dx, dx), y: clamp(y, -dy, dy) };
  }, [w, h]);

  useEffect(() => {
    const box = stage.current!;
    const zoom = (event: WheelEvent) => {
      event.preventDefault();
      const area = box.getBoundingClientRect();
      const x = event.clientX - area.left - area.width / 2;
      const y = event.clientY - area.top - area.height / 2;
      setView(prev => {
        const next = clamp(prev.zoom * Math.exp(-event.deltaY * 0.002), 1, 32);
        return limit(next, x - (x - prev.x) * next / prev.zoom, y - (y - prev.y) * next / prev.zoom);
      });
    };
    box.addEventListener('wheel', zoom, { passive: false });
    return () => box.removeEventListener('wheel', zoom);
  }, [limit]);

  const transform = `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
  const dividing = split && loaded === 'ready';
  return (
    <div className="se-compare" ref={stage} style={{ cursor: view.zoom > 1 ? 'grab' : 'default' }}
      onDoubleClick={() => { setCut(50); setView({ zoom: 1, x: 0, y: 0 }); }}
      onPointerDown={e => {
        if (e.button !== 0) return;
        e.stopPropagation();
        drag.current = { x: e.clientX - view.x, y: e.clientY - view.y, divider: !!(e.target as Element).closest('[role="slider"]') };
        e.currentTarget.setPointerCapture(e.pointerId);
      }}
      onPointerMove={e => {
        e.stopPropagation();
        const start = drag.current;
        if (!start) return;
        if (start.divider) {
          const area = e.currentTarget.getBoundingClientRect();
          setCut(clamp((e.clientX - area.left) / area.width * 100, 0, 100));
        } else setView(limit(view.zoom, e.clientX - start.x, e.clientY - start.y));
      }}
      onLostPointerCapture={() => { drag.current = null; }}>
      {dividing && <div className="se-compare-layer" style={{ clipPath: `inset(0 ${100 - cut}% 0 0)` }}>
        <img className="se-upscale-preview-img" alt="原图" src={source} style={{ transform }} />
      </div>}
      <div className="se-compare-layer" style={{ clipPath: dividing ? `inset(0 0 0 ${cut}%)` : undefined }}>
        <img className="se-upscale-preview-img" alt="超分结果" src={mediaPreviewUrl(output)} style={{ transform, visibility: loaded === 'ready' ? 'visible' : 'hidden' }}
          onLoad={e => {
            onSize(`${e.currentTarget.naturalWidth}×${e.currentTarget.naturalHeight}`);
            setLoaded('ready');
          }} onError={() => setLoaded('error')} />
      </div>
      {dividing && <div role="slider" className="se-compare-handle" tabIndex={0} aria-label="原图与超分结果分界"
        aria-valuenow={Math.round(cut)} aria-valuemin={0} aria-valuemax={100} style={{ left: `${cut}%` }}
        onKeyDown={e => {
          const values: Record<string, number> = { ArrowLeft: cut - 1, ArrowRight: cut + 1, Home: 0, End: 100 };
          if (!(e.key in values)) return;
          e.preventDefault();
          setCut(clamp(values[e.key], 0, 100));
        }} />}
      {loaded !== 'ready' && <div className="se-player-overlay">
        <span className="se-player-hint">{loaded === 'error' ? '无法读取超分结果，请检查输出文件' : '正在加载超分结果…'}</span>
      </div>}
    </div>
  );
}

function UpscaleImagePreview({
  result,
  mode,
  factor,
  filePath,
  rect,
  locked,
  disabled,
  onRectChange,
  onDimensionsChange,
}: {
  result?: string;
  mode: ViewMode;
  filePath: string;
  factor: number;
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

  const [resultSize, setResultSize] = useState('');
  useEffect(() => setResultSize(''), [result]);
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

  const comparing = !!result && mode !== 'original';
  const canEdit = Boolean(bounds && !locked && !disabled && !comparing);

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
            style={{ visibility: comparing ? 'hidden' : undefined }}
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
        {comparing && src && result && bounds && (
          <ImageCompare key={result} source={src} onSize={setResultSize} output={result} split={mode === 'split'} bounds={bounds} />
        )}
        {!comparing && visibleBox && visibleBox.w > 0 && visibleBox.h > 0 && (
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
          {comparing
            ? (resultSize ? ` · 超分 ${resultSize}` : '')
            : natural
            ? (isScaledFallback
              ? ` · 缩略预览（按原图 ${factor}× 处理）`
              : ` · ${natural.width}×${natural.height} → ${natural.width * factor}×${natural.height * factor}`)
            : ''}
        </span>
        <span className="se-upscale-image-hint">
          {comparing ? '滚轮缩放 · 拖动平移 · 双击复位' : locked
            ? (rect.length === 4 ? '文字区域已锁定' : '区域已锁定')
            : rect.length === 4
              ? (boxPixelLabel ? `文字区域 ${boxPixelLabel}` : '已框选文字区域')
              : '拖拽框选固定文字区域'}
        </span>
      </div>
    </div>
  );
}

export function UpscaleTab({ onManageModels }: { onManageModels: () => void }) {
  useAgentMediaExport('upscale');
  const fl = useFileList();
  const t = useTaskRunner();
  const playerRef = useRef<VideoPlayerHandle>(null);
  const activeVideo = useActiveMedia(fl.activePath, true);
  const [resultView, setResultView] = useResultView(t.running);

  const [status, setStatus] = useState<UpscaleStatus | null>(null);
  const [statusLoading, setStatusLoading] = useState(false);
  const [statusError, setStatusError] = useState<string | null>(null);
  const [downloadingModel, setDownloadingModel] = useState<string | null>(null);

  const [modelId, setModelId] = useState('');
  const [videoModelId, setVideoModelId] = useState('');
  const [imageSettings, setImageSettings] = useState<Record<string, any>>({});
  const [factors, setFactors] = useState({ image: 2, video: 2 });
  const [output, setOutput] = useState<OutputFormState>(() => ({ ...DEFAULT_OUTPUT_FORM }));
  const setOutputField = useCallback((key: keyof OutputFormState, value: string) => {
    setOutput((current) => ({ ...current, [key]: value }));
  }, []);
  const [autoText, setAutoText] = useState(false);
  // 按文件路径隔离手绘固定文字区，避免切换文件/图片↔视频时互相串台或被播放器重置覆盖
  const [textRectsByPath, setTextRectsByPath] = useState<Record<string, number[]>>({});
  const [applyRectToBatch, setApplyRectToBatch] = useState(false);
  const [rectLocked, setRectLocked] = useState(false);
  const [imageDims, setImageDims] = useState<{ width: number; height: number } | null>(null);

  const activePath = fl.activePath ?? '';
  const activePathRef = useRef(activePath);
  const [, refreshResult] = useState(0);
  useEffect(() => {
    const refresh = () => refreshResult(n => n + 1);
    window.addEventListener('upscale-result', refresh);
    return () => window.removeEventListener('upscale-result', refresh);
  }, []);
  const result = upscaleResult(activePath);
  const [view, setView] = useState<{ input: string; output: string; mode: ViewMode; time: number }>();
  const currentView = view?.input === activePath && view.output === result ? view : undefined;
  const mode = currentView?.mode ?? (result && isImagePath(activePath) ? 'split' : 'original');
  const videoPath = mode === 'result' && result ? result : activePath;
  const videoReady = useRef(false);
  const selectView = (next: ViewMode) => {
    if (!result || next === mode) return;
    const time = videoReady.current ? playerRef.current?.getCurrentTime() : currentView?.time;
    videoReady.current = false;
    setView({ input: activePath, output: result, mode: next, time: time ?? 0 });
  };
  useEffect(() => {
    activePathRef.current = activePath;
    videoReady.current = false;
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
    return 'image';
  }, [activeIsImage, activeIsVideo, fl.allPaths, fl.selectedPaths]);

  const outputPreviewExtension = previewKind === 'video' ? 'mkv' : 'png';

  const refreshStatus = useCallback(async () => {
    setStatusLoading(true);
    setStatusError(null);
    try {
      const next = await upscaleStatus();
      setStatus(next);
      setModelId(current => resolveUpscaleModelSelection(next.models, 'image', current, true));
      setVideoModelId(current => resolveUpscaleModelSelection(next.models, 'video', current, true));
    } catch (error: any) {
      const message = String(error?.message || error || '无法检测超分环境');
      setStatusError(message);
      setStatus(null);
      setModelId('');
      setVideoModelId('');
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

  const connected = Boolean(!statusError && status && status.connected !== false);
  const connectionMessage = statusError || (status && status.connected === false ? (status.reason || '请在设置的「模型管理」中安装共享推理环境') : null);

  const models = status?.models ?? [];
  const imageModels = useMemo(
    () => filterUpscaleModelsByKind(models, 'image'),
    [models],
  );
  const videoModels = useMemo(
    () => filterUpscaleModelsByKind(models, 'video'),
    [models],
  );
  const selectedImageModelInfo = imageModels.find(item => item.id === modelId) ?? null;
  const selectedVideoModelInfo = videoModels.find(item => item.id === videoModelId) ?? null;
  const previewModel = previewKind === 'image' ? selectedImageModelInfo : selectedVideoModelInfo;
  const imageScale = upscaleFactor(selectedImageModelInfo, factors.image);
  const videoScale = upscaleFactor(selectedVideoModelInfo, factors.video);
  const [presetName, setPresetName] = useState('');
  const nativeOptions: Record<string, any> = imageOptions(modelId, imageSettings);
  const presetParams = { ...nativeOptions, imageModel: modelId, videoModel: videoModelId, imageScale, videoScale, autoText,
    ...(textRect.length ? { textRect, applyRectToBatch } : {}), ...output };
  const outputPreviewSuffix = upscaleSuffix(previewModel, previewKind === 'image' ? imageScale : videoScale);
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
    if (kind === 'image') setModelId(modelId);
    if (kind === 'video') setVideoModelId(modelId);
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
        await upscaleDownload(modelId);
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
    // Ignore the reset fired by the player while switching between files.
    if (!videoReady.current) return;
    if (crop.w <= 0 || crop.h <= 0) {
      setActiveTextRect([]);
      return;
    }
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
    if (t.running) return;
    const rectSnapshot = { ...textRectsByPath };
    const sharedBatchRect = applyRectToBatch ? normalizeTextRect(textRect) : [];
    const outputSettings = toOutputSettings(output, presetName);
    const protectText = autoText;
    const snapshotImageModels = [...imageModels];
    const snapshotVideoModels = [...videoModels];

    void t.start(async () => {
      t.setDetail('正在读取素材列表');
      const files = await resolveTaskMediaFiles(
        fl.resolveLeafPaths,
        targets,
        isVisualMediaPath,
        t.appendLog,
      );
      if (t.isCancelled()) return;
      if (!files.length) throw new Error('没有可处理的图片或视频');

      let ok = 0;
      let bad = 0;
      const outputs: string[] = [];
      let activeIndex = 0;
      let activePrefix = '';
      let stage = '';
      let started = Date.now();
      let lastError = '';
      let activeFile = '';
      let lastStage = '';

      const unlisten = await subscribeUpscaleProgress((event) => {
        if (t.isCancelled()) return;
        if (event.operation !== 'run' || (event.sourcePath && event.sourcePath !== activeFile)) return;
        const pct = typeof event.percent === 'number' && Number.isFinite(event.percent)
          ? Math.max(0, Math.min(100, event.percent))
          : 0;
        const overall = Math.round(((activeIndex + pct / 100) / files.length) * 100);
        t.setProgress(Math.min(99, overall));
        if (activePrefix) {
          stage = formatUpscaleProgressDetail(event, `${activeIndex + 1}/${files.length}`);
          const label = event.detail?.split(' · ')[0]?.replace(/ \d+\/\d+$/, '');
          if (label && label !== lastStage) {
            lastStage = label;
            t.appendLog(label);
          }
          t.setDetail(stage);
        }
      });

      const timer = window.setInterval(() => {
        if (stage && !t.isCancelled()) t.setDetail(`${stage} · ${Math.floor((Date.now() - started) / 1000)} 秒`);
      }, 1000);
      try {
        for (let i = 0; i < files.length; i += 1) {
          if (t.isCancelled()) break;
          activeIndex = i;
          const file = files[i];
          activeFile = file;
          lastStage = '';
          started = Date.now();
          const isVideo = isVideoPath(file);
          const kindLabel = isVideo ? '视频' : '图片';
          const modelInfo = isVideo ? selectedVideoModelInfo : selectedImageModelInfo;
          const scale = isVideo ? videoScale : imageScale;
          const modelLabel = modelInfo?.suffix ? `${modelInfo.label} ${scale}×` : modelInfo?.label || `${kindLabel}模型`;
          const fileName = file.split(/[/\\]/).pop() || file;
          activePrefix = `(${i + 1}/${files.length}) ${modelLabel} · ${fileName}`;

          t.appendLog(fileLogEvent('file_start', file, i, files.length, 'normal', `使用 ${modelLabel} 超分`));
          stage = '正在读取素材信息 · ' + activePrefix;
          t.setDetail(stage);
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
              model: modelInfo.id,
              imageOptions: nativeOptions,
              scale,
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
            lastError = String(error?.message || error);
            t.appendLog(`[FAIL] ${file}: ${lastError}`);
            t.appendLog(fileLogEvent('file_end', file, i, files.length, 'fail', '超分失败'));
          }
          if (t.isCancelled()) break;
        }
      } finally {
        window.clearInterval(timer);
        unlisten();
      }

      if (!t.isCancelled()) t.setProgress(100);
      t.setOutputPaths(outputs);
      if (ok && !bad && !t.isCancelled() && files.includes(activePathRef.current)) setResultView('preview');
      if (bad > 0 && ok === 0 && !t.isCancelled()) {
        throw new Error(lastError || `全部失败 (${bad})`);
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
    const scales = selectedModel?.scales ?? [2];
    const currentScale = kind === 'image' ? imageScale : videoScale;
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
        label: model.scales?.length === 1 ? model.label.replace(/ \d+×$/, '') : model.label,
        value: model.id,
        tags: [statusTag],
        disabled: !model.compatible,
        description: model.downloadReason || model.reason || [
          model.scales && model.scales.length > 1 && model.scales.map(n => `${n}×`).join(' / '),
          model.kind === 'video' && (model.suffix ? '多帧增强，保留原声和字幕' : '逐帧增强'),
          model.requirements,
        ].filter(Boolean).join(' · '),
      };
    });
    const incompatibleModels = connected
      ? list.filter((model) => !model.compatible && model.reason)
      : [];
    const isDownloadingSelected = Boolean(selectedModel && downloadingModel === selectedModel.id);
    const canInstallSelected = Boolean(
      connected && selectedModel && selectedModel.compatible && !selectedModel.downloadReason && !selectedModel.installed,
    );
    const placeholder = statusLoading && !status
      ? '正在检测模型…'
      : !connected
        ? '安装运行环境后可选'
        : list.length === 0
          ? '暂无模型'
          : '暂无可用模型';

    return (
      <div className="se-upscale-model-field" key={kind}>
        <ui.FieldGrid tight>
          <ui.FieldLabel>{label}</ui.FieldLabel>
          <ui.ComboBox
            ariaLabel={`${label}模型`}
            value={selectedModel?.id ?? ''}
            options={options}
            onChange={(next) => onSelect(String(next))}
            disabled={t.running || !connected || list.length === 0}
            placeholder={placeholder}
          />
          {selectedModel && (
            <>
              <ui.FieldLabel>倍率</ui.FieldLabel>
              <ui.AnimatedSwitch className="se-upscale-scale" transitionKey={scales.join(',')}>
                {scales.length === 1 ? (
                  <span className="se-upscale-scale-fixed" aria-label={`${label}倍率固定为 ${scales[0]} 倍`}>{scales[0]}×（固定）</span>
                ) : (
                  <SegmentedSwitch
                    compact
                    ariaLabel={`${label}倍率`}
                    value={String(currentScale)}
                    disabled={t.running}
                    options={scales.map(n => ({
                      value: String(n),
                      label: `${n}×`,
                      title: n === 1 ? '原尺寸增强' : `宽高放大至原图的 ${n} 倍`,
                    }))}
                    onChange={value => setFactors(prev => ({ ...prev, [kind]: Number(value) }))}
                  />
                )}
              </ui.AnimatedSwitch>
            </>
          )}
        </ui.FieldGrid>

        {kind === 'image' && (
          <ui.AnimatedFieldGrid tight rows={imageOptionFields.filter(field => field.key in nativeOptions).map(field => {
            const { key, label } = field;
            const value = nativeOptions[key];
            const change = (v: string | number) => setImageSettings(prev => ({ ...prev, [key]: v }));
            return { id: key, content: <>
              <ui.FieldLabel>{label}</ui.FieldLabel>
              {field.kind === 'select' ? (
                <ui.ComboBox ariaLabel={label} value={value} options={field.options!} onChange={change} disabled={t.running} />
              ) : field.kind === 'number' ? (
                <ui.NumberField value={value} min={field.min!} max={field.max!} step={field.step} decimals={2} onChange={change} disabled={t.running} />
              ) : (
                <input aria-label={label} value={value} placeholder="可选" onChange={e => change(e.target.value)} disabled={t.running} />
              )}
            </> };
          })} />
        )}
        <ui.AnimatedCollapse open={canInstallSelected}>
          {selectedModel && <div className="se-upscale-model-action-row">
            <span className="se-upscale-model-action-note">
              {selectedModel.requirements}
            </span>
            <ui.Button
              icon={<IconImport size={14} />}
              disabled={t.running || statusLoading}
              onClick={() => installModel(selectedModel.id, selectedModel.label, selectedModel.kind)}
            >
              {isDownloadingSelected ? '下载并校验中…' : '下载模型'}
            </ui.Button>
          </div>}
        </ui.AnimatedCollapse>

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
      ? '环境缺失'
      : hasAnyReadyModel
        ? '已就绪'
        : models.some((m) => m.compatible)
          ? '待安装'
          : '环境受限';

  const textModelState = status?.textModel?.state ?? (connected ? 'missing' : 'unknown');
  const textModelReady = Boolean(status?.textModel?.ready);
  const isDownloadingText = downloadingModel === 'text';
  const canLockRect = textRect.length === 4 && !t.running;
  useEffect(() => {
    mediaPanels.upscale = (action, args) => {
      if (action === 'preview compare') {
        const value = args[0];
        if (value === 'status') return { input: activePath, output: result ?? null, mode };
        if (!result || !['original', 'result', ...(activeIsImage ? ['split'] : [])].includes(value)) {
          throw new Error('请先完成超分，分割对比仅支持图片');
        }
        selectView(value as ViewMode);
        setResultView('preview');
        return { accepted: true };
      }
      if (action === 'preview region-status') return { activePath, textRect, rectLocked, applyRectToBatch };
      if (!activeIsImage && !activeIsVideo) throw new Error('请先选择图片或视频');
      if (args.length === 1 && (!canLockRect || !['true','false'].includes(args[0]))) throw new Error('请先指定区域并使用 true 或 false');
      switch (action) {
        case 'preview region': {
          const [x, y, w, h] = args.map(Number);
          const rect = normalizeTextRect([x, y, w, h]);
          if (rectLocked || !rect.length || x < 0 || y < 0 || x+w > 1 || y+h > 1) throw new Error('区域已锁定或超出归一化范围');
          selectView('original');
          setActiveTextRect(rect);
          break;
        }
        case 'preview region-clear': clearTextRect(); break;
        case 'preview region-lock': setRectLocked(args[0] === 'true'); break;
        case 'preview region-batch': setApplyRectToBatch(args[0] === 'true'); break;
        default: throw new Error('未知区域操作');
      }
      return { accepted: true };
    };
    return () => { delete mediaPanels.upscale; };
  });

  return (
    <ToolWorkspace
      params={
        <>
          <PresetManager type="upscale" currentParams={presetParams} initialValues={presetParams}
            onApply={(p, name) => {
              setPresetName(name ?? '');
              setModelId(p.imageModel || resolveUpscaleModelSelection(models, 'image', '', false));
              setVideoModelId(p.videoModel || resolveUpscaleModelSelection(models, 'video', '', false));
              setImageSettings(imageOptions(p.imageModel, p));
              setFactors({ image: p.imageScale ?? 2, video: p.videoScale ?? 2 });
              setAutoText(!!p.autoText);
              if (Array.isArray(p.textRect)) {
                setActiveTextRect(p.textRect);
                setApplyRectToBatch(p.applyRectToBatch === true);
              }
              setOutput(normalizeOutputForm(p));
            }}
            fieldOptions={(key, form) => {
              const list = key.startsWith('image') ? imageModels : videoModels;
              const modelKey = key.startsWith('image') ? 'imageModel' : 'videoModel';
              if (key === modelKey) return [{ value: '', label: '自动选择' },
                ...list.map(m => ({ label: m.label, value: m.id, disabled: !m.compatible }))];
              if (key.endsWith('Scale')) return (list.find(m => m.id === form[modelKey])?.scales ?? [2])
                .map(value => ({ value, label: `${value}×` }));
            }}
          />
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
                  icon={<IconModels size={14} />}
                  title="打开设置中的模型管理"
                  ariaLabel="模型管理"
                  disabled={t.running}
                  onClick={onManageModels}
                />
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
                      {status.gpu}
                    </span>
                  </ui.FieldGrid>
                )}
              </div>
            ) : (
              <ui.FieldGrid tight>
                <ui.FieldLabel>默认设备</ui.FieldLabel>
                <span className="se-upscale-env-val" title={status?.gpu || ''}>
                  {statusLoading && !status
                    ? '正在检测...'
                    : (status?.gpu
                      ? status.gpu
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
              图片 · {imageDims.width}×{imageDims.height} → {imageDims.width * imageScale}×{imageDims.height * imageScale}
            </ui.VideoInfo>
          )}
          {activeIsVideo && activeVideo.info && (
            <ui.VideoInfo>
              视频 · {activeVideo.info.width}×{activeVideo.info.height} → {activeVideo.info.width * videoScale}×{activeVideo.info.height * videoScale} · {activeVideo.info.fps.toFixed(2)}fps · {formatTime(activeVideo.info.duration)}
            </ui.VideoInfo>
          )}

          <ui.ParamGroup title="超分模型">
            <div className="se-upscale-model-picker-list">
              {renderModelSelector(
                'image',
                '图片',
                imageModels,
                selectedImageModelInfo,
                setModelId,
              )}
              {renderModelSelector('video', '视频', videoModels, selectedVideoModelInfo, setVideoModelId)}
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
                      <span className="se-upscale-text-missing">未安装 (2.3 MB)</span>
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
                    <span className="se-upscale-text-unknown">尚未检测</span>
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
              {result && (mode !== 'original' || resultView !== 'preview') ? (
                <ui.Button className="se-compare-edit" disabled={t.running} onClick={() => {
                  setResultView('preview');
                  selectView('original');
                }}>{activeIsImage ? '在原图框选' : '在原片框选'}</ui.Button>
              ) : <ui.HintLabel>在预览中框选字幕、角标或水印，按素材分别保存。</ui.HintLabel>}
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
                  onClick={() => { selectView('original'); setRectLocked(locked => !locked); }}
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
          preview={<div className="se-player se-upscale-stage">
            <ui.AnimatedCollapse open={!!result}>
              {result && <SegmentedSwitch<ViewMode> compact ariaLabel="超分预览" value={mode}
                options={activeIsImage ? [
                  { value: 'original', label: '原图', title: '查看原图并框选文字区域' },
                  { value: 'split', label: '对比', title: '左侧原图，右侧超分结果' },
                  { value: 'result', label: '超分结果' },
                ] : [
                  { value: 'original', label: '原片' }, { value: 'result', label: '超分结果' },
                ]} onChange={selectView} />}
            </ui.AnimatedCollapse>
            {activeIsImage && activePath ? (
              <UpscaleImagePreview
                key={activePath}
                result={result}
                mode={mode}
                factor={imageScale}
                filePath={activePath}
                rect={textRect}
                locked={rectLocked}
                disabled={t.running}
                onRectChange={setActiveTextRect}
                onDimensionsChange={setImageDims}
              />
            ) : activeIsVideo ? (
              <VideoPlayer
                key={videoPath}
                ref={playerRef}
                src={mediaPreviewUrl(videoPath)}
                filePath={videoPath}
                alphaPreview={!!activeVideo.info?.has_alpha}
                cropEnabled={mode === 'original'}
                onMediaReady={() => {
                  videoReady.current = true;
                  const player = playerRef.current;
                  if (currentView?.time) player?.seek(currentView.time);
                  const size = player?.getMediaDimensions();
                  if (player && size && mode === 'original' && textRect.length === 4) {
                    const [x, y, w, h] = textRect;
                    player.setCropRect({ x: x * size.width, y: y * size.height, w: w * size.width, h: h * size.height });
                  }
                }}
                cropLocked={rectLocked}
                controlsDisabled={t.running}
                onCropChange={mode === 'original' ? handleVideoCropChange : undefined}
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
            )}
          </div>}
        />
      }
    />
  );
}
