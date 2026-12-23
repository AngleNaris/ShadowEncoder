import React from 'react';
import { openOutputDirectory } from '../lib/ffmpeg';
import type { QualityReport, QualityEvent } from '../lib/quality';
import * as ui from './ui';
import '../styles/quality.css';

const events = { black: '黑场', freeze: '冻结', silence: '静音' };
const units: Record<string, string> = {
  blur: '模糊指数', block: '块效应指数', 'signalstats.YDIF': '帧间亮度差',
  'signalstats.UAVG': 'U 均值', 'signalstats.VAVG': 'V 均值', lufs: '响度 LUFS',
  truePeakDbtp: '真峰 dBTP', lraLu: '响度范围 LU', 'aphasemeter.phase': '声道相关',
  rmsDbfs: 'RMS dBFS', peakDbfs: '峰值 dBFS', noiseFloorDbfs: '噪声底估计 dBFS',
  crest: '峰均比', dc: '直流偏移', dynamicDb: '动态范围 dB', samples: '样本数', rolloff: '滚降频率 Hz',
};
function metricLabel(key: string) {
  if (units[key]) return units[key];
  const parts = key.split('.');
  return [(parts[0] === 'overall' ? '全轨' : parts[0] === 'aspectralstats' ? 'ch' + parts[1] : parts[0]),
    units[parts[parts.length - 1]]].join(' ');
}

export function QualityResults({ reports, busy, rerun }: {
  reports: QualityReport[]; busy: boolean; rerun: (report: QualityReport, event?: QualityEvent) => void;
}) {
  return <div className="se-quality">
    <div className="quality-line"><strong>技术质量 · 抽检</strong><span>原分越高越好　未校准 · 不判合格</span></div>
    {reports.map(r => <article key={r.path}>
      <div className="quality-line"><strong title={r.path}>{r.path.split(/[\\/]/).pop()}</strong>
        {r.cached && <span>缓存</span>}
        {r.reportPath && <ui.Button title={r.reportPath} onClick={() => void openOutputDirectory(r.reportPath!)}>报告目录</ui.Button>}
        <ui.Button disabled={busy} onClick={() => rerun(r)}>重新评测</ui.Button>
      </div>
      {!r.tracks.length && <p>{r.summary}</p>}
      {r.tracks.filter(t => t.status !== 'not_applicable').map(t => <section key={t.stream}>
        <div className="quality-line">
          <span>流 {t.stream}　{t.model}</span>
          <strong>{t.raw == null ? '未测' : t.raw.toFixed(5)}</strong>
          <span>{t.status === 'partial' ? '部分结果' : t.status === 'failed' ? '解码失败' : '未分级'}</span>
        </div>
        {t.reason && <p className="quality-reason">{t.reason}</p>}
        <p className="quality-stats">
          {t.backend && <span>{t.backend}</span>}<span>{t.measured}/{t.planned} 窗</span>
          <span>覆盖 {t.coveredSeconds.toFixed(2)} s</span>
          {t.eligibleSeconds != null && <span>有效 {t.eligibleSeconds.toFixed(2)} / {t.duration.toFixed(2)} s</span>}
        </p>
        {t.lowest && <p>最低片段　{t.lowest[0].toFixed(5)} @ {t.lowest[1].toFixed(3)} s</p>}
        {t.metrics && <details><summary>FFmpeg 诊断与事件 · {t.events.length} 项{t.eventsTruncated ? '（已截断）' : ''}</summary>
          {t.events.map(e => <div key={e.id} className="quality-line">
            <span>{events[e.kind]} · {e.start.toFixed(3)} – {e.end.toFixed(3)} s</span>
            <span>{e.confirmed ? '已排除' : '待复核'}</span>
            <ui.Button disabled={busy} onClick={() => rerun(r, e)}>{e.confirmed ? '撤销并重算' : '确认事故并重算'}</ui.Button>
          </div>)}
          {t.cambi && <p>CAMBI 条带风险（越低越好）　{t.cambi.map(c => `帧 ${c.frame} · ${c.value.toFixed(3)}`).join('　')}</p>}
          {t.cambiReason && <p>CAMBI 未测 · {t.cambiReason}</p>}
          <div className="quality-metrics">{Object.entries(t.metrics).map(([k, v]) => <span key={k}>
            {metricLabel(k)}　{typeof v === 'number' ? +v.toFixed(4) : <>均值 {v.mean.toFixed(3)} · 峰值 {v.max.toFixed(3)} @ {v.at.toFixed(2)} s</>}
          </span>)}</div>
        </details>}
      </section>)}
    </article>)}
  </div>;
}
