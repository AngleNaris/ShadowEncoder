import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { isTauriRuntime, openOutputDirectory, pickPath } from '../lib/ffmpeg';
import { formatMattingBytes as size, type MattingModelEntry } from '../lib/matting';
import { subscribeUpscaleProgress } from '../lib/upscale';
import { IconCheckShield, IconFolder, IconImport, IconMore, IconTrash, IconUpdate } from './icons';
import { SegmentedSwitch } from './AlphaControls';
import * as ui from './ui';
import { useTaskRunner } from './tabs';
import '../styles/models.css';

type Model = MattingModelEntry & { scales?: number[]; present: boolean; runtimeReady?: boolean; runtimeReason?: string; requirements?: string; downloadReason?: string | null };
type Status = {
  models: Model[];
  dir: string;
  runtime: string | null;
  gpu: string | null;
  directml: boolean;
  error: string | null;
};

const categories = ['全部', '图片超分', '视频超分', '抠图', '文字检测'];
const descriptions: Record<string, string> = {
  real_esrgan_x2: '视频逐帧处理',
  text: '自动保护画面中的文字',
  rvm_mobilenetv3: '轻量人像抠图，适合视频',
  rvm_resnet50: '精细人像抠图，适合视频',
  ben2_base: '通用主体与插画抠图',
  ben2_base_cpu: 'BEN2 的 CPU 备用权重',
  birefnet_matting: '发丝、细边及半透明主体',
};
function group(model: Model) {
  if (model.usage.includes('upscale')) return [model.usage.includes('image') && '图片超分', model.usage.includes('video') && '视频超分'].filter(Boolean).join(' · ');
  return model.usage.includes('text') ? '文字检测' : '抠图';
}

function MoreActions({ label, disabled, items }: {
  label: string;
  disabled: boolean;
  items: ui.ContextMenuItem[];
}) {
  const [anchor, setAnchor] = useState<DOMRect | null>(null);
  const trigger = React.useRef<HTMLButtonElement>(null);
  return (
    <span onKeyDown={event => {
      if (event.key === 'Escape' && anchor) {
        event.preventDefault();
        trigger.current?.focus();
      }
    }}>
      <button
        type="button" ref={trigger} className="se-icon-btn"
        aria-label={label} title={label} aria-haspopup="menu" aria-expanded={!!anchor}
        data-kfl-overflow="true" disabled={disabled}
        onPointerDown={event => { if (anchor) event.stopPropagation(); }}
        onClick={event => setAnchor(anchor ? null : event.currentTarget.getBoundingClientRect())}
      ><IconMore size={16} /></button>
      <ui.ContextMenu
        open={!!anchor} x={anchor?.left ?? 0} y={(anchor?.bottom ?? 0) + 4}
        anchorTop={anchor?.top} items={items} onClose={() => setAnchor(null)}
      />
    </span>
  );
}

export function ModelManager({ onBusyChange }: { onBusyChange: (busy: boolean) => void }) {
  const task = useTaskRunner();
  const [status, setStatus] = useState<Status>();
  const [filter, setFilter] = useState('全部');
  const [notice, setNotice] = useState('');
  const [error, setError] = useState('');
  const [active, setActive] = useState('');
  const [confirm, setConfirm] = useState('');
  const [restart, setRestart] = useState<string[]>([]);
  const [retry, setRetry] = useState('');
  const confirmationCell = React.useRef<HTMLTableCellElement>(null);
  useEffect(() => {
    const cell = confirmationCell.current;
    if (!confirm || !cell) return;
    cell.querySelector<HTMLButtonElement>('button:last-child')?.focus();
    return () => {
      if (document.activeElement === document.body) cell.querySelector<HTMLButtonElement>('[aria-haspopup="menu"]')?.focus();
    };
  }, [confirm]);
  const refresh = useCallback(async () => {
    setError('');
    setConfirm('');
    try {
      if (!isTauriRuntime()) throw new Error('请在 Windows 桌面版管理本地模型');
      setStatus(await invoke<Status>('model_status'));
    } catch (e) { setError(String(e)); }
  }, []);
  useEffect(() => { void refresh(); }, [refresh]);

  const run = async (id: string, action: 'download' | 'verify' | 'remove' | 'install', name: string) => {
    onBusyChange(true);
    setActive(id);
    setConfirm('');
    setNotice('');
    setError('');
    const outcome = await task.start(async () => {
      const stop = await subscribeUpscaleProgress(event => {
        if (event.model === id && typeof event.percent === 'number') task.setProgress(Math.floor(event.percent));
      });
      try {
        if (action === 'install') await invoke('runtime_install', { runtimeId: id });
        else await invoke('model_action', { model: id, action });
      } finally { stop(); }
    });
    // 模型错误在当前设置页给出重试入口，避免工作页再弹一次任务失败。
    if (outcome.status === 'failed') task.clearError();
    setActive('');
    onBusyChange(false);
    await refresh();
    window.dispatchEvent(new Event('ai-models-changed'));
    if (outcome.status === 'failed') {
      setError(outcome.error);
      if (action === 'download') setRetry(id);
    } else if (outcome.status === 'canceled') setNotice('任务已取消');
    else if (action === 'install') {
      setRestart(previous => [...previous, id]);
      setNotice('环境已安装，请从 Manager 重新启动应用。');
    } else {
      setRetry('');
      setNotice(name + { download: ' 已下载并通过校验', verify: ' 校验通过', remove: ' 已从当前目录删除' }[action]);
    }
  };
  const changeDir = async (reset: boolean) => {
    try {
      const path = reset ? null : await pickPath('dir');
      if (!reset && !path) return;
      await invoke('model_change_dir', { path });
      await refresh();
      window.dispatchEvent(new Event('ai-models-changed'));
      setNotice('已切换模型目录，原目录中的文件保持不变。');
    } catch (e) { setError(String(e)); }
  };
  const models = status?.models ?? [];
  const ready = models.filter(m => m.ready);
  const busy = task.running || !!active;
  const cancel = <ui.Button onClick={task.cancel}>取消</ui.Button>;
  const runtimeReady = status?.runtime && !status.error;
  const cudaError = models.find(m => m.runtimeReady === false)?.runtimeReason;
  const visibleModels = models.filter(m => filter === '全部' || group(m).includes(filter));
  const message = error || notice || status?.error || (!status ? '正在检测本地环境…' : '');
  return (
    <section className="se-models" onKeyDown={event => {
      if (event.key === 'Escape' && confirm && !event.defaultPrevented) {
        event.preventDefault();
        setConfirm('');
      }
    }}>
      <header>
        {status && <span>已下载 {ready.length} / {models.length}　·　占用 {size(ready.reduce((n, m) => n + m.bytes, 0))}</span>}
        <ui.Button className="se-icon-btn" icon={<IconUpdate size={14} />} ariaLabel="重新检测" title="重新检测"
          disabled={busy} onClick={() => { setNotice(''); void refresh(); }} />
        {status && <MoreActions label="环境与目录操作" disabled={busy} items={[
          { label: '更改模型目录', icon: <IconFolder size={14} />, onSelect: () => void changeDir(false) },
          { label: '恢复默认目录', onSelect: () => void changeDir(true) },
          ...(runtimeReady ? [{ label: '修复 ONNX 环境', separatorBefore: true, disabled: restart.includes('onnx-dml'),
            onSelect: () => void run('onnx-dml', 'install', '') }] : []),
          ...(!cudaError ? [{ label: '修复 Encoder CUDA', disabled: restart.includes('encoder-cuda'),
            onSelect: () => void run('encoder-cuda', 'install', '') }] : []),
        ]} />}
      </header>
      {status && <>
        <div className="model-env">
          <div>
            <strong>运行环境</strong>
            <span title={status.runtime ?? ''}>ONNX Runtime</span>
            {active === 'onnx-dml' ? <span>Manager 正在安装…</span> :
              restart.includes('onnx-dml') ? <span>等待重启</span> :
              runtimeReady ? <span>{status.directml ? 'DirectML · ' + status.gpu : 'CPU 模式'}</span> :
              <ui.Button disabled={busy} icon={<IconImport size={14} />} title="通过 THE SHADOW Manager 安装 ONNX Runtime DirectML"
                onClick={() => void run('onnx-dml', 'install', '')}>安装环境</ui.Button>}
          </div>
          <div>
            <strong>CUDA 超分</strong>
            <span>Encoder CUDA · 可选</span>
            {active === 'encoder-cuda' ? <span>Manager 正在安装…</span> :
              restart.includes('encoder-cuda') ? <span>等待重启</span> :
              cudaError ? <ui.Button disabled={busy} icon={<IconImport size={14} />}
                onClick={() => void run('encoder-cuda', 'install', '')}>安装或修复</ui.Button> :
              <span className="ready">专用依赖已就绪</span>}
          </div>
          {cudaError && !restart.includes('encoder-cuda') && <small>{cudaError}</small>}
          <div>
            <strong>模型目录</strong>
            <span className="model-path" title={status.dir}>{status.dir}</span>
            <ui.Button className="se-icon-btn" icon={<IconFolder size={14} />} title="打开模型目录" ariaLabel="打开模型目录"
              onClick={() => void openOutputDirectory(status.dir).catch(e => setError(String(e)))} />
          </div>
        </div>
        <SegmentedSwitch ariaLabel="模型分类" value={filter}
          options={categories.map(value => ({ value, label: value }))}
          disabled={busy} onChange={value => { setFilter(value); setConfirm(''); }} />
      </>}
      <ui.AnimatedCollapse open={!!message}>
        <div role="status" className={error || status?.error ? 'warn' : 'ready'}>{message}</div>
      </ui.AnimatedCollapse>
      {status && <ui.AnimatedSwitch transitionKey={filter} className="model-list">
        <table>
          <thead><tr><th>模型</th><th>用途与要求</th><th>大小</th><th>状态</th><th>操作</th></tr></thead>
          <tbody>{visibleModels.map(m => (
            <tr key={m.id}>
              <td title={m.localPath}><strong>{m.id === 'ben2_base_cpu' ? 'BEN2 Base · CPU' : m.name}</strong><small>{m.license}</small></td>
              <td>{group(m)}{m.scales && m.scales.length > 1 && ' · ' + m.scales.map(n => `${n}×`).join(' / ')}
                <small>{m.requirements || descriptions[m.id]}</small>
                {m.downloadReason && <small className="warn">{m.downloadReason}</small>}
                {m.runtimeReady === false && !m.downloadReason && <small className="warn">需安装 Encoder CUDA 才能运行</small>}
              </td>
              <td>{size(m.bytes)}</td>
              <td>{active === m.id ? <ui.ProgressBar value={task.progress} running height={26} /> :
                <ui.StatusBadge text={m.ready ? '已下载' : m.present ? '文件不完整' : '未下载'}
                  tone={m.ready ? 'success' : m.present ? 'warning' : 'idle'} />}</td>
              <td ref={confirm === m.id ? confirmationCell : undefined}>
                <div className="model-actions" key={active === m.id ? 'running' : confirm === m.id ? 'confirm' : 'idle'}
                  data-persistent={!m.ready || active === m.id || confirm === m.id}>
                  {active === m.id ? cancel : confirm === m.id ? <>
                    <ui.Button className="se-btn-danger" title={m.localPath}
                      onClick={() => void run(m.id, 'remove', m.name)}>确认删除</ui.Button>
                    <ui.Button onClick={() => setConfirm('')}>取消</ui.Button>
                  </> : <>
                    {!m.ready && <ui.Button icon={<IconImport size={14} />} disabled={busy || !!m.downloadReason}
                      title={m.downloadReason || (m.runtimeReady !== undefined ? '从上游下载并校验代码和权重' : undefined)} onClick={() => void run(m.id, 'download', m.name)}>
                      {retry === m.id ? '重试' : m.present ? '补全' : '下载'}
                    </ui.Button>}
                    {m.present && <MoreActions label={m.name + ' 更多操作'} disabled={busy} items={[
                      { label: '校验模型', icon: <IconCheckShield size={14} />, onSelect: () => void run(m.id, 'verify', m.name) },
                      { label: '删除模型', danger: true, icon: <IconTrash size={14} />, onSelect: () => setConfirm(m.id) },
                    ]} />}
                  </>}
                </div>
              </td>
            </tr>
          ))}</tbody>
        </table>
      </ui.AnimatedSwitch>}
    </section>
  );
}
