// ShadowEncoder 主框架 —— 左侧导航轨 + 三列工作区：共享素材 | 工具参数 | 结果
import React, { useCallback, useDeferredValue, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { EncodeTab, MixTab, CheckTab, AlphaTab, ScreenshotTab, ExportTab, TaskRunnerProvider, useTaskRunner } from "./components/tabs";
import { DitBackupTab, DitWorkflowTab } from "./components/DitTabs";
import { UpscaleTab } from "./components/UpscaleTab";
import { SegmentedSwitch } from "./components/AlphaControls";
import { ModelManager } from "./components/ModelManager";
import { MattingTab } from "./components/MattingTab";
import { MediaPickerDialog } from "./components/MediaPickerDialog";
import * as ui from "./components/ui";
import { ResizeHandle } from "./components/ResizeHandle";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getVersion } from "@tauri-apps/api/app";
import { updateCheck, openPath, openUrl } from "./lib/ffmpeg";
import { FileListProvider, useFileList } from "./lib/fileListContext";
import { isAudioVisualPath, isVideoPath, isVisualMediaPath } from "./lib/mediaExtensions";
import { isMattingSupportedPath } from "./lib/matting";
import { ColumnLayoutProvider, useColumnLayout } from "./lib/columnLayoutContext";
import { PresetStoreProvider } from "./components/presetSystem";
import {
  IconAlpha, IconCheckShield, IconClip, IconClose, IconCopy, IconEncode,
  IconExport, IconFolder, IconGif, IconList, IconMatting, IconMix, IconShot, IconUpdate, IconUpscale, IconWebp,
} from "./components/icons";
import { AppThemeProvider, useAppTheme } from "./lib/AppThemeProvider";
import { normalizeThemeAccent } from "./lib/themeAccent";
import type { ThemePreference } from "./lib/themePreference";
import {
  cancelAgentTask,
  getAgentSnapshot,
  subscribeAgentStateChanged,
  updateAgentTask,
  type AgentTaskSnapshot,
} from "./lib/agentApi";
import { currentAgentTask, waitForAgentTaskHandler } from "./lib/agentTaskBridge";
import appIcon from "./assets/icon.svg";
import { useModalLayerRegistration } from "./lib/modalLayer";
import { VideoPlayerVisibilityProvider } from "./components/VideoPlayer";

type TabDef = {
  key: string;
  label: string;
  desc: string;
  icon: React.ReactNode;
  Comp: React.ComponentType<{ onManageModels: () => void; onQualityMode?: (scan: boolean) => void }>;
  acceptsFile?: (path: string) => boolean;
};

// 工作页按创作流程排列，模型管理归入应用设置。
const TABS: TabDef[] = [
  { key: "encode", label: "转码", desc: "按预设参数批量转码，自动避开同名文件", icon: <IconEncode size={20} />, Comp: EncodeTab, acceptsFile: isAudioVisualPath },
  { key: "clip", label: "截取", desc: "按时间范围导出 MOV / MP4 片段", icon: <IconClip size={20} />, Comp: () => <ExportTab format="clip" />, acceptsFile: isVideoPath },
  { key: "shot", label: "截图", desc: "按时间点与裁剪区域导出图片", icon: <IconShot size={20} />, Comp: ScreenshotTab, acceptsFile: isVideoPath },
  { key: "sequence", label: "序列帧", desc: "按时间范围导出 JPEG、PNG 等图片序列", icon: <IconCopy size={20} />, Comp: () => <ExportTab format="sequence" />, acceptsFile: isVideoPath },
  { key: "gif", label: "GIF", desc: "将片段导出为 GIF 动图", icon: <IconGif size={20} />, Comp: () => <ExportTab format="gif" />, acceptsFile: isVideoPath },
  { key: "webp", label: "WebP", desc: "将片段导出为 WebP 动图", icon: <IconWebp size={20} />, Comp: () => <ExportTab format="webp" />, acceptsFile: isVideoPath },
  { key: "upscale", label: "超分", desc: "图片与视频按模型支持的倍率增强，保留原件", icon: <IconUpscale size={20} />, Comp: UpscaleTab, acceptsFile: isVisualMediaPath },
  { key: "matting", label: "抠图", desc: "本地 DirectML 人像与通用主体去背景，支持透明与拆解输出", icon: <IconMatting size={20} />, Comp: MattingTab, acceptsFile: isMattingSupportedPath },
  { key: "alpha", label: "透明通道", desc: "双向合成透明视频与拆解 RGB / Alpha（独立双视频或四方向拼接）", icon: <IconAlpha size={20} />, Comp: AlphaTab, acceptsFile: isVideoPath },
  { key: "mix", label: "混音", desc: "EBU R128 响度标准化与动态压缩", icon: <IconMix size={20} />, Comp: MixTab, acceptsFile: isAudioVisualPath },
  { key: "check", label: "检测", desc: "校验编码规范或抽检音画质量", icon: <IconCheckShield size={20} />, Comp: CheckTab, acceptsFile: isVideoPath },
  { key: "dit-backup", label: "备份", desc: "多目标素材备份、移动与 MD5 完整性校验", icon: <IconFolder size={20} />, Comp: DitBackupTab },
  { key: "dit-workflow", label: "流程", desc: "串行编排备份、转码、混音与检测", icon: <IconList size={20} />, Comp: DitWorkflowTab },
];

import { useDesktopActions } from './lib/desktopActions';
import { PRESET_TYPES } from './lib/presetStorage';

const AGENT_TASK_TAB: Record<AgentTaskSnapshot['function'], string> = {
  encode: 'encode',
  mix: 'mix',
  check: 'check',
  alpha: 'alpha', upscale: 'upscale', matting: 'matting',
  screenshot: 'shot', gif: 'gif', webp: 'webp', segment: 'clip', sequence: 'sequence',
  backup: 'dit-backup',
  workflow: 'dit-workflow',
};

const AGENT_TASK_LABEL: Record<AgentTaskSnapshot['function'], string> = {
  encode: '转码',
  mix: '混音',
  check: '检测',
  alpha: '透明通道', upscale: '超分', matting: '抠图',
  screenshot: '截图', gif: 'GIF', webp: 'WebP', segment: '截取', sequence: '序列帧',
  backup: '备份',
  workflow: '流程',
};

// Tauri 运行时会用 getVersion() 读取真实版本号；此处仅作浏览器直开 Vite 时的回退值
const FALLBACK_APP_VERSION = "2.3.2";
const PROJECT_GITHUB_URL = "https://github.com/AngleNaris/shadowencoder";

const THEME_ACCENT_OPTIONS = [
  { value: '#6d5da5', label: '默认紫' },
  { value: '#3578a8', label: '冷蓝' },
  { value: '#23858c', label: '青绿' },
  { value: '#3f7f5f', label: '松绿' },
  { value: '#9b6a2f', label: '琥珀' },
  { value: '#a24f63', label: '玫红' },
] as const;

type UpdateCheckInfo = {
  current_version?: string;
  latest_version?: string;
  update_available?: boolean;
  notes?: string;
  release_url?: string;
  error?: string;
};

function BrandRayField() {
  return (
    <span className="se-brand-rays" aria-hidden="true">
      {Array.from({ length: 14 }, (_, index) => <i key={index} />)}
    </span>
  );
}

function UpdateDialog({ onClose, version }: { onClose: () => void; version: string }) {
  useModalLayerRegistration();
  const [info, setInfo] = useState<UpdateCheckInfo | null>(null);
  const [checking, setChecking] = useState(false);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  useEffect(() => {
    previousFocusRef.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      previousFocusRef.current?.focus();
    };
  }, [onClose]);
  const check = useCallback(async () => {
    setChecking(true);
    try {
      setInfo(await updateCheck() as UpdateCheckInfo);
    } catch (e: any) {
      setInfo({ error: String(e?.message || e) });
    } finally {
      setChecking(false);
    }
  }, []);
  useEffect(() => { void check(); }, [check]);

  const statusTone = checking ? "running" : info?.error
    ? "error"
    : info?.update_available ? "warning" : "success";
  const statusBadge = checking ? "检查中" : info?.error
    ? "检查失败"
    : info?.update_available ? "有新版本" : "已是最新";
  const statusTitle = checking ? "正在检查更新" : info?.error
    ? "暂时无法完成检查"
    : info?.update_available ? "发现可用更新" : "当前已是最新版本";
  const statusDetail = checking ? "正在连接更新服务，请稍候"
    : info?.error ? "请稍后重新检查"
    : info?.update_available ? "请在 THE SHADOW Manager 中更新" : "当前安装版本无需更新";
  const displayedVersion = (info?.update_available ? info.latest_version : info?.current_version) || version;
  const repositoryUrl = info?.release_url || PROJECT_GITHUB_URL;

  return createPortal(
    <div className="se-dialog-backdrop" onClick={onClose}>
      <div
        className="se-dialog se-update-dialog"
        role="dialog"
        aria-modal="true"
        aria-label="应用更新"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="se-dialog-head">
          <span className="se-dialog-title">应用更新</span>
          <button type="button" className="se-dialog-close" onClick={onClose} title="关闭" aria-label="关闭">
            <IconClose size={14} />
          </button>
        </div>
        <div className="se-dialog-body">
          <div className="se-update-identity">
            <span className="se-update-logo-mark">
              <BrandRayField />
              <img className="se-update-logo" src={appIcon} alt="ShadowEncoder" />
            </span>
            <div className="se-update-identity-copy">
              <strong>ShadowEncoder</strong>
              <span>版本 v{version}</span>
            </div>
          </div>

          <div className="se-update-status">
            <div className="se-update-status-copy">
              <span className="se-update-status-label">版本状态</span>
              <strong>{statusTitle}</strong>
              <span>{statusDetail}</span>
            </div>
            <div className="se-update-status-meta">
              <ui.StatusBadge text={statusBadge} tone={statusTone} />
              <span className="se-update-version">v{displayedVersion}</span>
            </div>
          </div>

          <ui.AnimatedHeight>
            {info?.error && !checking ? (
              <div className="se-update-message is-error">{info.error}</div>
            ) : null}
            {info?.notes && !info.error && !checking ? (
              <div className="se-update-message">
                <span>更新说明</span>
                <p>{info.notes}</p>
              </div>
            ) : null}
          </ui.AnimatedHeight>

          <button
            type="button"
            className="se-update-repository"
            title="打开更新渠道"
            onClick={() => {
              void openUrl(repositoryUrl).catch((error) => {
                setInfo((current) => ({
                  ...current,
                  error: String(error?.message || error),
                }));
              });
            }}
          >
            <span>更新渠道</span>
            <strong>THE SHADOW Manager</strong>
            <IconExport size={14} />
          </button>
        </div>
        <div className="se-dialog-foot">
          <ui.Button icon={<IconUpdate size={14} />} onClick={() => { void check(); }} disabled={checking}>
            重新检查
          </ui.Button>
          <ui.Button primary icon={<IconClose size={14} />} onClick={onClose}>
            关闭
          </ui.Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

type SettingsPage = "appearance" | "models";

function AppSettingsDialog({
  initialPage,
  preference,
  highContrast,
  accentColor,
  onPreferenceChange,
  onHighContrastChange,
  onAccentColorChange,
  onClose: close,
}: {
  initialPage: SettingsPage;
  preference: ThemePreference;
  highContrast: boolean;
  accentColor: string;
  onPreferenceChange: (preference: ThemePreference) => void;
  onHighContrastChange: (enabled: boolean) => void;
  onAccentColorChange: (accent: string) => void;
  onClose: () => void;
}) {
  useModalLayerRegistration();
  const [page, setPage] = useState(initialPage);
  const [modelBusy, setModelBusy] = useState(false);
  const [closing, setClosing] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);
  const onClose = useCallback(() => {
    if (!modelBusy) setClosing(true);
  }, [modelBusy]);
  const [accentDraft, setAccentDraft] = useState(accentColor.toUpperCase());
  useEffect(() => {
    const previous = document.activeElement;
    dialogRef.current?.focus();
    return () => { if (previous instanceof HTMLElement) previous.focus(); };
  }, []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const dialog = dialogRef.current;
      if (!dialog || closing || event.defaultPrevented) return;
      if (event.key === "Tab") {
        const scope = document.querySelector('.se-context-menu:not(.is-closing)') ?? dialog;
        const controls = scope.querySelectorAll<HTMLElement>('button:enabled, input:enabled');
        const first = controls[0];
        const last = controls[controls.length - 1];
        if (first && (!scope.contains(document.activeElement) || document.activeElement === (event.shiftKey ? first : last))) {
          event.preventDefault();
          (event.shiftKey ? last : first).focus();
        }
      }
      if (event.key === "Escape" && !dialog.querySelector('[aria-haspopup="menu"][aria-expanded="true"]')) {
        event.preventDefault();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [closing, onClose]);
  useEffect(() => setAccentDraft(accentColor.toUpperCase()), [accentColor]);
  const options: { value: ThemePreference; label: string }[] = [
    { value: 'system', label: '跟随系统' },
    { value: 'dark', label: '深色' },
    { value: 'light', label: '浅色' },
  ];
  const commitAccent = (value: string) => {
    const normalized = normalizeThemeAccent(value);
    if (!normalized) return;
    setAccentDraft(normalized.toUpperCase());
    onAccentColorChange(normalized);
  };

  return createPortal(
    <div className={`se-dialog-backdrop${closing ? " is-closing" : ""}`} onClick={onClose}>
      <div
        ref={dialogRef}
        tabIndex={-1}
        className={`se-dialog se-settings-dialog${closing ? " is-closing" : ""}`}
        data-page={page}
        onAnimationEnd={event => {
          if (event.target === event.currentTarget && closing && event.animationName === "se-dialog-out") close();
        }}
        role="dialog"
        aria-modal="true"
        aria-label="应用设置"
        onClick={(event) => event.stopPropagation()}
      >
        <div className="se-dialog-head">
          <span className="se-dialog-title">应用设置</span>
          <button type="button" className="se-dialog-close" disabled={modelBusy} onClick={onClose} title="关闭" aria-label="关闭">
            <IconClose size={14} />
          </button>
        </div>
        <div className="se-settings-pages">
          <SegmentedSwitch<SettingsPage>
            ariaLabel="设置分类"
            value={page}
            options={[{ value: "appearance", label: "外观" }, { value: "models", label: "模型管理" }]}
            disabled={modelBusy}
            onChange={setPage}
          />
        </div>
        <ui.AnimatedSwitch transitionKey={page}>
          {page === "models" ? <ModelManager onBusyChange={setModelBusy} /> : (
          <div className="se-dialog-body">
            <section className="se-settings-section">
              <div className="se-settings-section-head">
                <strong>外观模式</strong>
              </div>
              <div className="se-settings-theme-options" role="radiogroup" aria-label="应用主题">
                {options.map((option) => (
                  <button
                    type="button"
                    role="radio"
                    aria-checked={preference === option.value}
                    key={option.value}
                    className={preference === option.value ? 'is-active' : undefined}
                    onClick={() => onPreferenceChange(option.value)}
                  >
                    {option.label}
                  </button>
                ))}
              </div>
            </section>

            <section className="se-settings-section">
              <div className="se-settings-section-head">
                <strong>主题色</strong>
              </div>
              <div className="se-settings-accent-row">
                <div className="se-settings-swatches" aria-label="预设主题色">
                  {THEME_ACCENT_OPTIONS.map((option) => (
                    <button
                      type="button"
                      key={option.value}
                      className={`se-settings-swatch${accentColor === option.value ? ' is-active' : ''}`}
                      style={{ '--swatch-color': option.value } as React.CSSProperties}
                      onClick={() => commitAccent(option.value)}
                      title={option.label}
                      aria-label={option.label}
                      aria-pressed={accentColor === option.value}
                    />
                  ))}
                  <label className="se-settings-color-picker" title="选择自定义颜色">
                    <input
                      type="color"
                      value={accentColor}
                      onChange={(event) => commitAccent(event.target.value)}
                      aria-label="选择自定义主题色"
                    />
                    <span style={{ '--swatch-color': accentColor } as React.CSSProperties} />
                  </label>
                </div>
                <input
                  className="se-settings-hex-input"
                  value={accentDraft}
                  maxLength={7}
                  spellCheck={false}
                  aria-label="主题色十六进制值"
                  onChange={(event) => {
                    const value = event.target.value;
                    setAccentDraft(value.toUpperCase());
                    const normalized = normalizeThemeAccent(value);
                    if (normalized) onAccentColorChange(normalized);
                  }}
                  onBlur={() => setAccentDraft(accentColor.toUpperCase())}
                  onKeyDown={(event) => {
                    if (event.key === 'Enter') event.currentTarget.blur();
                  }}
                />
              </div>
            </section>

            <section className="se-settings-section se-settings-display-section">
              <div className="se-settings-section-head">
                <strong>辅助显示</strong>
              </div>
              <div className="se-settings-contrast-option">
                <ui.Checkbox checked={highContrast} onChange={onHighContrastChange}>
                  高对比度
                </ui.Checkbox>
              </div>
            </section>
          </div>
          )}
        </ui.AnimatedSwitch>
        <div className="se-dialog-foot">
          <ui.Button icon={<IconClose size={14} />} disabled={modelBusy} onClick={onClose}>关闭</ui.Button>
        </div>
      </div>
    </div>,
    document.body,
  );
}

function SharedFilesColumn({ disabled = false, acceptsFile }: {
  disabled?: boolean;
  acceptsFile?: (path: string) => boolean;
}) {
  const fl = useFileList();
  const [pickerOpen, setPickerOpen] = useState(false);

  return (
    <>
      <ui.SharedFilePanel
        items={fl.items}
        totalCount={fl.totalCount}
        selectedCount={fl.selectedCount}
        hasSelection={fl.hasSelection}
        allSelected={fl.allSelected}
        groups={fl.groupStates}
        activePath={fl.activePath}
        onDrop={fl.addPaths}
        onToggleSelect={fl.toggleSelect}
        onToggleExpanded={fl.toggleExpanded}
        onActivate={fl.setActivePath}
        onOpen={(path) => { void openPath(path).catch((error) => console.error('打开文件失败', error)); }}
        onRemove={fl.removePath}
        onClear={fl.clear}
        onSelectAll={fl.selectAll}
        onClearSelection={fl.clearSelection}
        onCreateGroup={() => { fl.createGroup(); }}
        onRenameGroup={fl.renameGroup}
        onRemoveGroup={fl.removeGroup}
        onRemoveSelectionFromGroup={fl.removeSelectionFromGroup}
        onToggleGroupChecked={fl.toggleGroupChecked}
        onRemoveGroupMember={fl.removeGroupMember}
        onReorderRoots={fl.reorderRoots}
        onReorderSiblings={fl.reorderSiblings}
        onReorderGroups={fl.reorderGroups}
        onReorderGroupMember={fl.reorderGroupMember}
        onPick={() => setPickerOpen(true)}
        acceptsFile={acceptsFile}
        disabled={disabled}
      />
      <MediaPickerDialog
        open={pickerOpen}
        onClose={() => setPickerOpen(false)}
        onConfirm={fl.addPaths}
      />
    </>
  );
}

function AppShell() {
  const [tab, setTab] = useState(0);
  const [qualityScan, setQualityScan] = useState(false);
  const renderedTab = useDeferredValue(tab);
  const [visitedTabs, setVisitedTabs] = useState(() => new Set([0]));
  const [settingsPage, setSettingsPage] = useState<SettingsPage | null>(null);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [appVersion, setAppVersion] = useState(FALLBACK_APP_VERSION);
  const openSettings = useCallback(() => setSettingsPage("appearance"), []);
  const openModels = useCallback(() => setSettingsPage("models"), []);
  const closeSettings = useCallback(() => setSettingsPage(null), []);
  const {
    preference: themePreference,
    highContrast,
    accentColor,
    setPreference: setThemePreference,
    setHighContrast,
    setAccentColor,
  } = useAppTheme();
  const [agentTaskState, setAgentTaskState] = useState<AgentTaskSnapshot | null>(null);
  const [activeAgentTaskId, setActiveAgentTaskId] = useState<string | null>(null);
  const { wFiles, resizeFiles } = useColumnLayout();
  const fl = useFileList();
  const task = useTaskRunner();
  const taskRef = useRef(task);
  const activeAgentTaskRef = useRef<string | null>(null);
  const lastAgentSequence = useRef(-1);
  const claimedAgentTasksRef = useRef(new Set<string>());
  const cancelRequestedRef = useRef(new Set<string>());
  const terminalizingAgentTasksRef = useRef(new Set<string>());
  const progressUpdateRef = useRef({ progress: 0, detail: '' });
  const progressTimerRef = useRef<ReturnType<typeof globalThis.setTimeout> | null>(null);
  const progressWriteQueueRef = useRef<Promise<void>>(Promise.resolve());
  const lastAgentProgressRef = useRef({ taskId: '', progress: 0 });
  const railNavRef = useRef<HTMLDivElement | null>(null);

  // 滚动条出现在导航轨右侧时，条目内容盒会被吃掉 4px；
  // 把滚动条宽度写入 --se-scrollbar-width，条目宽度补回同宽，使 hover/active
  // 高亮铺满整条导航轨并紧贴左右边缘，内容与底部按钮保持对齐居中
  useLayoutEffect(() => {
    const element = railNavRef.current;
    if (!element) return;
    let frame = 0;
    const measure = () => {
      frame = 0;
      const scrollbarWidth = Math.max(0, Math.min(12, element.offsetWidth - element.clientWidth));
      element.style.setProperty('--se-scrollbar-width', `${scrollbarWidth}px`);
    };
    const schedule = () => {
      if (frame) cancelAnimationFrame(frame);
      frame = requestAnimationFrame(measure);
    };
    const resizeObserver = new ResizeObserver(schedule);
    resizeObserver.observe(element);
    measure();
    return () => {
      resizeObserver.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, []);

  // 版本号由 Tauri 运行时提供（与 tauri.conf.json / Cargo.toml 一致），
  // 避免发布新版本后 UI 上残留旧版号；浏览器直开 Vite 时保留回退值

  taskRef.current = task;

  const switchTab = useCallback((targetTab: number) => {
    if (taskRef.current.running) return;
    setTab((currentTab) => currentTab === targetTab ? currentTab : targetTab);
  }, []);

  useDesktopActions(
    PRESET_TYPES.find(type => AGENT_TASK_TAB[type] === TABS[renderedTab].key)!,
    type => switchTab(TABS.findIndex(tab => tab.key === AGENT_TASK_TAB[type])),
  );

  useEffect(() => {
    railNavRef.current?.children[renderedTab]?.scrollIntoView({ block: "nearest" });
    setVisitedTabs((current) => {
      if (current.has(renderedTab)) return current;
      return new Set(current).add(renderedTab);
    });
  }, [renderedTab]);

  const refreshAgentTaskState = useCallback(async () => {
    try {
      const snapshot = await getAgentSnapshot();
      const current = currentAgentTask(snapshot, lastAgentSequence.current);
      if (current === undefined) return;
      lastAgentSequence.current = snapshot.sequence;
      for (const ids of [claimedAgentTasksRef.current, cancelRequestedRef.current]) {
        for (const id of ids) {
          if (id !== current?.id && id !== activeAgentTaskRef.current) ids.delete(id);
        }
      }
      setAgentTaskState(current);
    } catch (error) {
      // 浏览器预览模式或服务尚未完成初始化时不影响普通 GUI 使用。
      if (import.meta.env.DEV) console.debug('Agent 状态暂不可用', error);
    }
  }, []);

  useEffect(() => {
    getVersion().then(setAppVersion).catch(() => {
      // 浏览器直开 Vite 时无 Tauri 运行时，保留回退版本号
    });
  }, []);

  useEffect(() => {
    try {
      getCurrentWindow().setTitle(`ShadowEncoder v${appVersion}`);
    } catch {
      // 浏览器直开 Vite 时无 Tauri 运行时，忽略
    }
  }, [appVersion]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | null = null;
    void refreshAgentTaskState();
    void subscribeAgentStateChanged(() => {
      if (!disposed) void refreshAgentTaskState();
    }).then((cleanup) => {
      if (disposed) cleanup();
      else {
        unlisten = cleanup;
        void refreshAgentTaskState();
      }
    }).catch(error => console.error('Agent 事件订阅失败', error));
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [refreshAgentTaskState]);

  useEffect(() => {
    const current = agentTaskState;
    if (!current) return;

    if (current.status === 'cancel_requested') {
      cancelRequestedRef.current.add(current.id);
      if (activeAgentTaskRef.current === current.id) {
        void task.cancel();
      } else if (!claimedAgentTasksRef.current.has(current.id)) {
        claimedAgentTasksRef.current.add(current.id);
        void updateAgentTask(current.id, {
          status: 'canceled',
          progress: current.progress,
          detail: '任务在开始前已取消',
          outputPaths: [],
        }).catch((error) => console.error('回写 Agent 取消状态失败', error));
      }
      return;
    }

    if (current.status === 'running' && activeAgentTaskRef.current !== current.id) {
      if (claimedAgentTasksRef.current.has(current.id)) return;
      claimedAgentTasksRef.current.add(current.id);
      void updateAgentTask(current.id, {
        status: 'failed',
        progress: current.progress,
        detail: '应用已重启，无法恢复此前的运行中任务',
        outputPaths: [],
        error: '应用已重启，无法恢复此前的运行中任务',
      }).catch((error) => console.error('清理失效 Agent 任务失败', error));
      return;
    }

    if (current.status !== 'requested'
      || task.running
      || activeAgentTaskRef.current
      || claimedAgentTasksRef.current.has(current.id)) {
      return;
    }

    claimedAgentTasksRef.current.add(current.id);
    activeAgentTaskRef.current = current.id;
    lastAgentProgressRef.current = { taskId: current.id, progress: 0 };
    setActiveAgentTaskId(current.id);
    const targetTab = TABS.findIndex((item) => item.key === AGENT_TASK_TAB[current.function]);
    if (targetTab >= 0) setTab(targetTab);

    void (async () => {
      try {
        await updateAgentTask(current.id, {
          status: 'running',
          progress: 0,
          detail: `Agent 正在启动${AGENT_TASK_LABEL[current.function]}任务`,
          outputPaths: [],
        });
        const handler = await waitForAgentTaskHandler(current.function);
        if (cancelRequestedRef.current.has(current.id)) {
          await updateAgentTask(current.id, {
            status: 'canceled',
            progress: 0,
            detail: '任务在开始前已取消',
            outputPaths: [],
          });
          return;
        }

        const outcome = await handler(current);
        terminalizingAgentTasksRef.current.add(current.id);
        if (progressTimerRef.current) {
          globalThis.clearTimeout(progressTimerRef.current);
          progressTimerRef.current = null;
        }
        await progressWriteQueueRef.current;
        if (outcome.status === 'completed' && !cancelRequestedRef.current.has(current.id)) {
          await updateAgentTask(current.id, {
            status: 'completed',
            progress: 100,
            detail: outcome.value.detail,
            outputPaths: outcome.value.outputPaths,
          });
        } else if (outcome.status !== 'failed' || cancelRequestedRef.current.has(current.id)) {
          await updateAgentTask(current.id, {
            status: 'canceled',
            progress: taskRef.current.progress,
            detail: '任务已取消',
            outputPaths: [],
          });
        } else {
          await updateAgentTask(current.id, {
            status: 'failed',
            progress: taskRef.current.progress,
            detail: '任务失败',
            outputPaths: [],
            error: outcome.error,
          });
        }
      } catch (error: any) {
        const message = String(error?.message || error);
        try {
          const snapshot = await getAgentSnapshot();
          const latest = snapshot.tasks.find((item) => item.id === current.id);
          const canceled = latest?.status === 'cancel_requested'
            || cancelRequestedRef.current.has(current.id);
          await updateAgentTask(current.id, canceled ? {
            status: 'canceled',
            progress: latest?.progress ?? taskRef.current.progress,
            detail: '任务已取消',
            outputPaths: [],
          } : {
            status: 'failed',
            progress: latest?.progress ?? taskRef.current.progress,
            detail: '任务启动失败',
            outputPaths: [],
            error: message,
          });
        } catch (updateError) {
          console.error('回写 Agent 任务终态失败', updateError);
        }
      } finally {
        terminalizingAgentTasksRef.current.delete(current.id);
        cancelRequestedRef.current.delete(current.id);
        if (activeAgentTaskRef.current === current.id) activeAgentTaskRef.current = null;
        setActiveAgentTaskId((value) => value === current.id ? null : value);
        void refreshAgentTaskState();
      }
    })();
  }, [agentTaskState, refreshAgentTaskState, task.cancel, task.running]);

  useEffect(() => {
    const taskId = activeAgentTaskRef.current;
    if (!taskId || !task.running || !task.isCancelled() || cancelRequestedRef.current.has(taskId)) return;
    cancelRequestedRef.current.add(taskId);
    void cancelAgentTask(taskId).catch((error) => {
      console.error('同步 Agent 取消请求失败', error);
    });
  }, [activeAgentTaskId, task.detail, task.isCancelled, task.running]);

  useEffect(() => {
    if (!activeAgentTaskId || !task.running) return;
    progressUpdateRef.current = {
      progress: Math.max(0, Math.min(100, task.progress)),
      detail: task.detail,
    };
    if (progressTimerRef.current) return;
    progressTimerRef.current = globalThis.setTimeout(() => {
      progressTimerRef.current = null;
      const taskId = activeAgentTaskRef.current;
      if (!taskId
        || cancelRequestedRef.current.has(taskId)
        || terminalizingAgentTasksRef.current.has(taskId)) return;
      const update = progressUpdateRef.current;
      const previous = lastAgentProgressRef.current.taskId === taskId
        ? lastAgentProgressRef.current.progress
        : 0;
      const progress = Math.max(previous, update.progress);
      lastAgentProgressRef.current = { taskId, progress };
      progressWriteQueueRef.current = progressWriteQueueRef.current.then(async () => {
        if (activeAgentTaskRef.current !== taskId
          || cancelRequestedRef.current.has(taskId)
          || terminalizingAgentTasksRef.current.has(taskId)) return;
        await updateAgentTask(taskId, {
          status: 'running',
          progress,
          detail: update.detail,
        });
      }).catch((error) => console.error('回写 Agent 任务进度失败', error));
    }, 350);
  }, [activeAgentTaskId, task.detail, task.progress, task.running]);

  useEffect(() => () => {
    if (progressTimerRef.current) globalThis.clearTimeout(progressTimerRef.current);
  }, []);

  return (
    <div className="se-app-frame">
      <div className={`se-app${task.running ? ' is-task-running' : ''}`} aria-busy={task.running}>
      {/* 左侧功能导航轨 */}
      <nav className="se-rail">
        <button
          type="button"
          className="se-rail-brand"
          onClick={openSettings}
          disabled={task.running}
          title="应用设置"
          aria-label="打开应用设置"
        >
          <span className="se-rail-brand-mark">
            <BrandRayField />
            <img className="se-rail-brand-icon" src={appIcon} alt="" />
          </span>
        </button>
        <div className="se-rail-nav" ref={railNavRef}>
          {TABS.map((t, i) => (
            <button
              key={t.key}
              type="button"
              className={`se-rail-item${i === tab ? " active" : ""}`}
              onClick={() => switchTab(i)}
              title={`${t.label} — ${t.desc}`}
              disabled={task.running}
            >
              {t.icon}
              <span className="se-rail-label">{t.label}</span>
            </button>
          ))}
        </div>
        <div className="se-rail-foot">
          <button className="se-rail-item" onClick={() => setUpdateOpen(true)} title="检查更新" disabled={task.running}>
            <IconUpdate size={18} />
            <span className="se-rail-label">更新</span>
          </button>
          <span className="se-rail-version">v{appVersion}</span>
        </div>
      </nav>

      {/* 主区：工作区 + 状态栏 */}
      <div className="se-main">
        <div className="se-body">
          <div
            className="se-col-files"
            style={{ flex: `0 0 ${wFiles}px`, width: wFiles, minWidth: wFiles }}
          >
            <SharedFilesColumn disabled={task.running} acceptsFile={TABS[renderedTab].key === 'check' && qualityScan ? isAudioVisualPath : TABS[renderedTab].acceptsFile} />
          </div>
          <ResizeHandle onDelta={resizeFiles} />
          <div className="se-col-tool">
            {TABS.map((item, index) => {
              if (!visitedTabs.has(index) && index !== renderedTab) return null;
              const TabComponent = item.Comp;
              const active = index === renderedTab;
              return (
                <div className="se-tab-surface" hidden={!active} key={item.key}>
                  <VideoPlayerVisibilityProvider active={active}>
                    <TabComponent onManageModels={openModels} onQualityMode={setQualityScan} />
                  </VideoPlayerVisibilityProvider>
                </div>
              );
            })}
          </div>
        </div>

        <div className="se-statusbar">
          <span className="grow">
            素材 {fl.totalCount} · 已勾选 {fl.selectedCount}
          </span>
          <span className="author">@繁星之子卡萨蒂亚</span>
        </div>
      </div>

        {settingsPage && (
          <AppSettingsDialog
            initialPage={settingsPage}
            preference={themePreference}
            highContrast={highContrast}
            accentColor={accentColor}
            onPreferenceChange={setThemePreference}
            onHighContrastChange={setHighContrast}
            onAccentColorChange={setAccentColor}
            onClose={closeSettings}
          />
        )}
        {updateOpen && <UpdateDialog onClose={() => setUpdateOpen(false)} version={appVersion} />}
      </div>

    </div>
  );
}

export function App() {
  return (
    <AppThemeProvider>
      <FileListProvider>
        <PresetStoreProvider>
          <ColumnLayoutProvider>
            <TaskRunnerProvider>
              <AppShell />
            </TaskRunnerProvider>
          </ColumnLayoutProvider>
        </PresetStoreProvider>
      </FileListProvider>
    </AppThemeProvider>
  );
}
