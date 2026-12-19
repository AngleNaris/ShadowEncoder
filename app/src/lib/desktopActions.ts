import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import catalog from '../../agent-cli/resources/commands.json';
import { usePresetRepository } from '../components/presetSystem';
import { useTaskRunner } from '../components/tabs';
import { prepareDesktopWorkflow, prepareBackupMove, successfulBackupOutputs } from '../components/DitTabs';
import { useAppTheme } from './AppThemeProvider';
import { normalizeThemeAccent } from './themeAccent';
import { useFileList } from './fileListContext';
import { isTauriRuntime, runDitBackup } from './ffmpeg';
import { createPresetId, parsePresetImport, PRESET_TYPES, type PresetType } from './presetStorage';
import { mediaPanels, panels, player, previewChange, previewDate } from './desktopBindings';

type Command = {
  action: string; args: string[]; session: string; requestId: string; reply: string;
  revision?: number; confirm?: string;
};

function requireValue<T>(value: T | null | undefined | false, message: string, code = 'VALIDATION_ERROR'): T {
  if (!value) throw Object.assign(new Error(message), { code });
  return value;
}

function functionType(name: string) {
  return requireValue(PRESET_TYPES.find(type => type === name), '未知功能，请查看 capabilities');
}

export function useDesktopActions(current: PresetType, switchTo: (type: PresetType) => void) {
  const files = useFileList();
  const theme = useAppTheme();
  const task = useTaskRunner();
  const repo = usePresetRepository();
  const handler = useRef(handle);
  handler.current = handle;

  async function handle(request: Command) {
    const { action, args, revision, confirm } = request;
    const spec = catalog.commands.find(c => c.name === action && c.desktop);
    if (!spec || args.length !== spec.params?.length || args.some(v => !v.trim()) ||
      (confirm != null && !spec.previewRequired) || (spec.revision && !Number.isSafeInteger(revision))) {
      throw new Error(spec?.usage ?? '未知桌面命令');
    }
    const [a, b, c] = args;
    const ok = { accepted: true };
    const changed = () => window.dispatchEvent(new Event('ai-models-changed'));
    const models = () => invoke<{ dir: string; models: { id: string; present: boolean; localPath: string; bytes: number }[] }>('model_status');
    switch (action) {
      case 'desktop status': {
        const { running, detail, error, progress, logs, outputPaths, pass, fail } = task;
        return { current, running, detail, error, progress, logs: logs.slice(-30), outputPaths, pass, fail };
      }
      case 'desktop cancel': await task.cancel(); return ok;
      case 'settings show': return { theme: theme.preference, accent: theme.accentColor, highContrast: theme.highContrast };
      case 'model list': return models();
      case 'source tree': return { items: files.items, active: files.activePath, selected: files.selectedPaths };
      case 'group list': return files.groupStates;
      case 'workflow show': return requireValue(repo.presets.workflow.find(p => p.id === a), '流程不存在');
      case 'preset export': return { type: functionType(a), presets: repo.presets[functionType(a)] };
      case 'preview status': return player.command?.(action, args) ?? { available: false };
    }
    requireValue(!task.running, '请等待当前任务结束', 'TASK_BUSY');
    if (action === 'preview matte' || action.startsWith('preview region') || action === 'preview compare') {
      const type = action === 'preview matte' ? 'matting' : 'upscale';
      requireValue(current === type, '请先运行 desktop tab ' + type);
      return requireValue(mediaPanels[type], '工作页尚未就绪')(action, args);
    }
    if (action.startsWith('preview ')) return requireValue(player.command, '请先打开包含播放器的工作页')(action, args);
    if (action.includes('reorder')) requireValue(['before', 'after'].includes(args[args.length - 1]), spec.usage);
    const after = args[args.length - 1] === 'after';
    if (action.startsWith('group ') && action !== 'group create') {
      const group = requireValue(files.groups.find(g => g.id === a), '分组不存在');
      if (action === 'group reorder') requireValue(files.groups.some(g => g.id === b), '目标分组不存在');
      if (action === 'group reorder-member') requireValue(group.paths.includes(b) && group.paths.includes(c), '成员不在分组内');
    }
    switch (action) {
      case 'desktop tab': switchTo(functionType(a)); return ok;
      case 'settings set':
        if (a === 'theme' && (b === 'system' || b === 'light' || b === 'dark')) theme.setPreference(b);
        else if (a === 'accent' && normalizeThemeAccent(b)) theme.setAccentColor(b);
        else if (a === 'highContrast' && ['true','false'].includes(b)) theme.setHighContrast(b === 'true');
        else throw new Error('请选择 theme system|light|dark、accent #RRGGBB 或 highContrast true|false');
        return ok;
      case 'model directory':
        await invoke('model_change_dir', { path: a === 'default' ? null : a });
        changed();
        return ok;
      case 'model download':
      case 'model verify':
      case 'model install-runtime':
      case 'model remove': {
        if (a) {
          const { dir, models: list } = await models();
          const model = requireValue(list.find(m => m.id === a), '未知模型，请先运行 model list');
          if (action === 'model remove') {
            requireValue(model.present, '当前目录没有此模型');
            const preview = previewChange(request, { dir, model: a, path: model.localPath, bytes: model.bytes });
            if (preview) return preview;
          }
        }
        void task.start(async () => {
          if (action === 'model install-runtime') await invoke('runtime_install');
          else await invoke('model_action', { model: a, action: action.slice(6) });
        }).finally(changed);
        return ok;
      }
      case 'source toggle':
        requireValue(files.items.some(i => i.path === a), '请先展开对应素材目录');
        files.toggleSelect(a); return ok;
      case 'source activate':
        requireValue(files.allPaths.includes(a) || files.items.some(i => i.path === a), '素材不存在');
        files.setActivePath(a); return ok;
      case 'source expand':
        requireValue(files.items.some(i => i.path === a && i.isDirectory), '请选择可见目录');
        files.toggleExpanded(a); return ok;
      case 'source select-all': files.selectAll(); return ok;
      case 'source select-none': files.clearSelection(); return ok;
      case 'source clear': {
        const preview = previewChange(request, { roots: files.paths, groups: files.groups, diskFilesDeleted: false });
        if (preview) return preview;
        files.clear(); return ok;
      }
      case 'source reorder':
        requireValue(files.paths.includes(a) && files.paths.includes(b), '请选择顶层素材');
        files.reorderRoots(a, b, after); return ok;
      case 'source reorder-child':
        requireValue([b,c].every(path => files.items.some(i => i.path === path && i.parentPath === a)), '请选择同层素材');
        files.reorderSiblings(a, b, c, after); return ok;
      case 'group create': return { id: requireValue(files.createGroup(a), '请先勾选素材') };
      case 'group rename': files.renameGroup(a, b); return ok;
      case 'group remove': {
        const preview = previewChange(request, { group: files.groups.find(g => g.id === a), diskFilesDeleted: false });
        if (preview) return preview;
        files.removeGroup(a); return ok;
      }
      case 'group remove-member':
        requireValue(files.groups.some(g => g.id === a && g.paths.includes(b)), '成员不在分组内');
        files.removeGroupMember(a, b); return ok;
      case 'group add-selection': files.addSelectionToGroup(a); return ok;
      case 'group remove-selection': files.removeSelectionFromGroup(a); return ok;
      case 'group select': case 'group unselect': files.setGroupChecked(a, action === 'group select'); return ok;
      case 'group reorder': files.reorderGroups(a, b, after); return ok;
      case 'group reorder-member': files.reorderGroupMember(a, b, c, after); return ok;
    }
    const preset = spec.revision ? requireValue(Object.values(repo.presets).flat().find(p => p.id === a), '找不到预设') : null;
    if (preset) requireValue((preset.revision ?? 1) === revision, '预设版本已变化', 'REVISION_CONFLICT');
    const type = preset?.type ?? functionType(a);
    const list = repo.presets[type];
    const append = async (items: typeof list) => {
      const saved = await repo.commit(type, [...list, ...items]);
      return saved.filter(p => items.some(item => item.id === p.id));
    };
    switch (action) {
      case 'workflow run': {
        requireValue(preset?.type === 'workflow', '需要流程预设');
        const plan = await prepareDesktopWorkflow(preset!, Object.values(repo.presets).flat(), files, task);
        const preview = previewChange(request, plan.impact);
        if (preview) return preview;
        void task.start(plan.run);
        return ok;
      }
      case 'backup move': {
        requireValue(preset?.type === 'backup', '需要备份预设');
        const sources = await files.resolveLeafPaths(files.selectedSourcePaths);
        const plan = prepareBackupMove(preset!.params, sources, previewDate(confirm));
        const preview = previewChange(request, plan);
        if (preview) return preview;
        void task.start(async () => {
          const summary = await runDitBackup(plan);
          task.setPass(summary.completedFiles);
          task.setFail(summary.failedFiles);
          task.setOutputPaths(successfulBackupOutputs(summary));
          if (summary.failedFiles) throw new Error(`${summary.failedFiles} 个文件备份失败`);
        });
        return ok;
      }
      case 'preset import': return append(parsePresetImport(b, type, Object.values(repo.presets).flat()));
      case 'preset duplicate': return append([{ ...preset!, id: createPresetId(), name: b, revision: 1 }]);
      case 'preset reorder': {
        const next = list.filter(p => p.id !== a);
        const index = next.findIndex(p => p.id === b);
        requireValue(index >= 0, '需要另一个同类型预设');
        next.splice(index + Number(after), 0, preset!);
        return repo.commit(type, next);
      }
      case 'preset apply':
      case 'preset save-current':
      case 'preset update-current':
      case 'preset current': {
        if (current !== type) switchTo(type);
        for (let i = 0; i < 40 && !panels.has(type); i++) await new Promise(resolve => setTimeout(resolve, 40));
        const panel = requireValue(panels.get(type), '工作页尚未就绪');
        if (action === 'preset apply') { panel.apply(a); return ok; }
        const params = requireValue(panel.params, '当前工作页没有参数');
        if (action === 'preset current') return { type, params, saveIssue: panel.saveIssue };
        if (panel.saveIssue) throw new Error(panel.saveIssue);
        if (action === 'preset save-current') return append([{ id: createPresetId(), name: b, type, params, revision: 1 }]);
        const saved = await repo.commit(type, list.map(p => p.id === a ? { ...p, params, revision: revision! + 1 } : p));
        return saved.find(p => p.id === a);
      }
      default: throw new Error('未知桌面命令');
    }
  }

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const webview = getCurrentWebview();
    let disposed = false;
    const stop = webview.listen<Command | { probe: true; reply: string }>('shadowencoder://desktop-action', async ({ payload }) => {
      if (disposed) return;
      if ('probe' in payload) return webview.emit(payload.reply, true);
      try {
        const result = await handler.current(payload);
        await webview.emit(payload.reply, { ok: true, result });
      } catch (error: any) {
        await webview.emit(payload.reply, { ok: false, code: error?.code || 'VALIDATION_ERROR', message: String(error?.message ?? error) });
      }
    });
    return () => { disposed = true; void stop.then(unlisten => unlisten()); };
  }, []);
}
