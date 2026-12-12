// Windows 超分辨率 Tauri 命令封装、Wave 1B 实时进度、模型就绪校验与文字保护工具
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { cancelFfmpeg, isTauriRuntime, type OutputSettings } from './ffmpeg';
import { isImagePath, isVideoPath } from './mediaExtensions';

export type UpscaleModelKind = 'image' | 'video';
export type UpscaleModelId = string;

export interface UpscaleModelStatus {
  id: string;
  label: string;
  kind: UpscaleModelKind;
  compatible: boolean;
  installed: boolean;
  reason: string;
}

export interface UpscaleTextModelStatus {
  ready: boolean;
  state: 'ready' | 'missing' | 'unknown';
}

export interface UpscaleStatus {
  gpu: string;
  connected?: boolean;
  reason?: string;
  modelDir?: string;
  vramFree?: number | null;
  textModel?: UpscaleTextModelStatus;
  models: UpscaleModelStatus[];
}

export interface UpscaleProgressEvent {
  operation?: string;
  model?: string;
  phase?: 'download' | 'queued' | 'inference' | 'video' | 'mux' | 'complete' | string;
  completed?: number | null;
  total?: number | null;
  percent?: number;
  detail?: string;
  sourcePath?: string | null;
}

export interface UpscaleRunRequest {
  modelDir: string;
  model: UpscaleModelId;
  input: string;
  output: OutputSettings;
  autoText: boolean;
  rect: number[];
}

export function filterUpscaleModelsByKind(
  models: readonly UpscaleModelStatus[],
  kind: UpscaleModelKind,
): UpscaleModelStatus[] {
  return models.filter((item) => item.kind === kind);
}

export function resolveUpscaleModelSelection(
  models: readonly UpscaleModelStatus[],
  kind: UpscaleModelKind,
  currentId: string,
  preferCurrent: boolean,
): string {
  const candidates = filterUpscaleModelsByKind(models, kind);
  if (preferCurrent && currentId) {
    const kept = candidates.find((item) => item.id === currentId && item.compatible);
    if (kept) return kept.id;
  }
  const ready = candidates.find((item) => item.compatible && item.installed);
  if (ready) return ready.id;
  const installable = candidates.find((item) => item.compatible);
  if (installable) return installable.id;
  return '';
}

export function normalizeTextRect(rect: readonly number[] | null | undefined): number[] {
  if (!rect || rect.length !== 4) return [];
  const [rawX, rawY, rawW, rawH] = rect;
  if (![rawX, rawY, rawW, rawH].every((value) => Number.isFinite(value))) return [];
  const x = Math.max(0, Math.min(1, rawX));
  const y = Math.max(0, Math.min(1, rawY));
  const w = Math.max(0, Math.min(1 - x, rawW));
  const h = Math.max(0, Math.min(1 - y, rawH));
  if (w <= 0.0001 || h <= 0.0001) return [];
  const rx = Number(x.toFixed(6));
  const ry = Number(y.toFixed(6));
  const rw = Number(Math.min(1 - rx, w).toFixed(6));
  const rh = Number(Math.min(1 - ry, h).toFixed(6));
  if (rw <= 0 || rh <= 0) return [];
  return [rx, ry, rw, rh];
}

export function evaluateUpscaleTargetReadiness(input: {
  status: UpscaleStatus | null;
  statusLoading: boolean;
  statusError: string | null;
  selectedImageModel: UpscaleModelStatus | null;
  selectedVideoModel: UpscaleModelStatus | null;
  targetPaths: readonly string[];
  autoText?: boolean;
}): { ready: boolean; reason?: string } {
  const {
    status,
    statusLoading,
    statusError,
    selectedImageModel,
    selectedVideoModel,
    targetPaths,
    autoText = false,
  } = input;

  if (statusLoading) return { ready: false, reason: '正在检测运行环境...' };
  if (statusError) return { ready: false, reason: statusError };
  if (!status || status.connected === false) {
    return { ready: false, reason: status?.reason || '请先启动本机 ComfyUI 服务' };
  }

  const imageReady = Boolean(selectedImageModel?.compatible && selectedImageModel.installed);
  const videoReady = Boolean(selectedVideoModel?.compatible && selectedVideoModel.installed);
  const hasImages = targetPaths.some(isImagePath);
  const hasVideos = targetPaths.some(isVideoPath);

  if (hasImages && !imageReady) {
    if (selectedImageModel?.compatible && !selectedImageModel.installed) {
      return { ready: false, reason: `请先安装图片超分模型 ${selectedImageModel.label}` };
    }
    const imgReason = status.models.find((m) => m.kind === 'image' && m.reason)?.reason;
    return { ready: false, reason: imgReason || '当前没有可用的图片超分模型' };
  }
  if (hasVideos && !videoReady) {
    if (selectedVideoModel?.compatible && !selectedVideoModel.installed) {
      return { ready: false, reason: `请先安装视频超分模型 ${selectedVideoModel.label}` };
    }
    const vidReason = status.models.find((m) => m.kind === 'video' && m.reason)?.reason;
    return { ready: false, reason: vidReason || '当前没有可用的视频超分模型' };
  }

  if (!hasImages && !hasVideos) {
    if (!imageReady && !videoReady) {
      const installable = [selectedImageModel, selectedVideoModel].find(
        (m): m is UpscaleModelStatus => Boolean(m && m.compatible && !m.installed),
      );
      if (installable) return { ready: false, reason: `请先安装 ${installable.label}` };
      const firstReason = status.models.find((m) => !m.compatible && m.reason)?.reason;
      return { ready: false, reason: firstReason || '请先安装至少一个可用超分模型' };
    }
  }
  if (autoText && status.textModel && !status.textModel.ready) {
    return { ready: false, reason: '请先下载自动文字保护模型，或关闭自动文字保护' };
  }
  return { ready: true };
}

function formatByteSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const gb = bytes / (1024 ** 3);
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / (1024 ** 2);
  return `${mb.toFixed(1)} MB`;
}

export function formatUpscaleProgressDetail(
  event: UpscaleProgressEvent,
  fallbackPrefix: string,
): string {
  const pct = typeof event.percent === 'number' && Number.isFinite(event.percent)
    ? Math.max(0, Math.min(100, Math.round(event.percent)))
    : null;
  if (event.phase === 'download') {
    const done = typeof event.completed === 'number' ? formatByteSize(event.completed) : '';
    const total = typeof event.total === 'number' && event.total > 0 ? formatByteSize(event.total) : '';
    const sizeInfo = done && total ? ` (${done} / ${total})` : '';
    const nameInfo = event.detail ? ` · ${event.detail}` : '';
    return `${fallbackPrefix}${pct !== null ? ` · ${pct}%` : ''}${sizeInfo}${nameInfo}`;
  }
  if (event.detail) {
    return `${fallbackPrefix} · ${event.detail}`;
  }
  const phaseLabel: Record<string, string> = {
    queued: '等待 ComfyUI 队列',
    inference: '正在超分推理',
    video: '文字保护与帧后处理',
    mux: '正在无损封装音轨',
    complete: '处理完成',
  };
  const stage = phaseLabel[event.phase ?? ''] || '正在处理';
  return pct !== null ? `${fallbackPrefix} · ${stage} (${pct}%)` : `${fallbackPrefix} · ${stage}`;
}

export function upscaleStatus(modelDir = ''): Promise<UpscaleStatus> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('超分辨率仅在 Windows 桌面端运行，当前为浏览器预览模式'));
  }
  return invoke<UpscaleStatus>('upscale_status', { modelDir });
}

export function upscaleDownload(modelDir: string, model: string): Promise<null> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('超分辨率仅在 Windows 桌面端运行'));
  }
  return invoke<null>('upscale_download', { modelDir, model });
}

export function upscaleRun(req: UpscaleRunRequest): Promise<string> {
  if (!isTauriRuntime()) {
    return Promise.reject(new Error('超分辨率仅在 Windows 桌面端运行'));
  }
  return invoke<string>('upscale_run', {
    modelDir: req.modelDir,
    model: req.model,
    input: req.input,
    output: req.output,
    autoText: req.autoText,
    rect: normalizeTextRect(req.rect),
  });
}

export function upscaleCancel(): Promise<void> {
  if (!isTauriRuntime()) return Promise.resolve();
  return cancelFfmpeg().then(() => undefined);
}

export function subscribeUpscaleProgress(cb: (event: UpscaleProgressEvent) => void): Promise<UnlistenFn> {
  if (!isTauriRuntime()) return Promise.resolve(() => {});
  return getCurrentWebview().listen<UpscaleProgressEvent>('upscale-progress', (event) => cb(event.payload));
}
