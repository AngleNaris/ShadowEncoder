import { invoke } from '@tauri-apps/api/core';

export type QualityEvent = { id: string; kind: 'black' | 'silence' | 'freeze'; start: number; end: number; confirmed: boolean };
type Metric = number | { mean: number; n: number; at: number; max: number };
export type QualityTrack = {
  stream: number; kind: 'video' | 'audio'; model: string; backend?: string;
  status: 'partial' | 'measured' | 'unavailable' | 'failed' | 'not_applicable';
  raw: number | null; duration: number; eligibleSeconds?: number; coveredSeconds: number;
  planned: number; measured: number; lowest?: [number, number]; reason?: string;
  events: QualityEvent[]; eventsTruncated?: boolean; metrics?: Record<string, Metric>;
  cambi?: Array<{ frame: number; value: number }>; cambiReason?: string;
};
export type QualityReport = {
  asset: string; path: string; reportPath?: string; cached?: boolean; elapsedMs: number;
  summary: string; status: string; tracks: QualityTrack[];
};
export function scanQuality(paths: string[], recursive = false, review?: { asset: string; ids: string[] }, force = false) {
  return invoke<QualityReport[]>('scan_quality', { paths, recursive, review, force });
}
export function qualityResult(reports: QualityReport[]) {
  const incomplete = reports.filter(r => r.status !== 'measured').length;
  const detail = reports.map(r => [r.path?.split(/[\\/]/).pop(), r.summary].filter(Boolean).join(' · ')).join(' · ').slice(0, 1500);
  return {
    outputPaths: reports.flatMap(r => r.reportPath ? [r.reportPath] : []),
    detail: `质量抽检 ${reports.length} 项，${incomplete} 项未测或不完整 · 未分级，待复核 · ${detail}`,
  };
}
