import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import {
  registerAgentTaskHandler,
  waitForAgentTaskHandler,
} from '../src/lib/agentTaskBridge.ts';

test('Agent 任务桥等待当前功能页挂载并在卸载后释放执行器', async () => {
  const pending = waitForAgentTaskHandler('encode', 100);
  const handler = async () => ({ status: 'canceled' });
  const unregister = registerAgentTaskHandler('encode', handler);
  assert.equal(await pending, handler);
  unregister();
  await assert.rejects(waitForAgentTaskHandler('encode', 5), /执行器超时/);
});

test('13 类 Agent 任务都复用 GUI 执行链并应用非破坏约束', async () => {
  const [app, tabs, ditTabs] = await Promise.all([
    readFile(new URL('../src/App.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/tabs.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/DitTabs.tsx', import.meta.url), 'utf8'),
  ]);

  for (const taskFunction of ['encode', 'mix', 'check']) {
    assert.match(tabs, new RegExp(`registerAgentTaskHandler\\('${taskFunction}'`));
  }
  for (const taskFunction of ['backup', 'workflow']) {
    assert.match(ditTabs, new RegExp(`registerAgentTaskHandler\\('${taskFunction}'`));
  }
  assert.match(tabs, /useAgentMediaExport\('alpha'\)/);
  for (const name of ['Upscale', 'Matting']) {
    const source = await readFile(new URL(`../src/components/${name}Tab.tsx`, import.meta.url), 'utf8');
    assert.ok(source.includes(`useAgentMediaExport('${name.toLowerCase()}')`));
  }
  assert.match(tabs, /useAgentMediaExport\('screenshot'\)/);
  assert.match(tabs, /useAgentMediaExport\(format === 'clip' \? 'segment' : format\)/);
  assert.match(tabs, /uniqueName:\s*true/);
  assert.match(ditTabs, /operation:\s*'copy',\s*reuseIdentical:\s*false/);
  assert.match(ditTabs, /uniqueName:\s*true/);
  assert.match(app, /waitForAgentTaskHandler\(current\.function\)/);
  assert.match(app, /status:\s*'completed'/);
  assert.match(app, /status:\s*'failed'/);
  assert.match(app, /status:\s*'canceled'/);
});

test('Agent 执行只消费冻结预设快照并串行回写取消与进度', async () => {
  const [app, tabs, ditTabs] = await Promise.all([
    readFile(new URL('../src/App.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/tabs.tsx', import.meta.url), 'utf8'),
    readFile(new URL('../src/components/DitTabs.tsx', import.meta.url), 'utf8'),
  ]);

  assert.match(tabs, /const encoders = task\.presetSnapshots\.filter[\s\S]*runMediaAction\(kind, file, preset, encoders/);
  assert.match(ditTabs, /workflowPresetSets\(agentTask\.presetSnapshots\)/);
  assert.doesNotMatch(tabs, /requireAgentPreset\(agentPresets/);
  assert.match(ditTabs, /findPreset\(agentTask\.presetSnapshots, agentTask\.presetId, '备份', 'backup'\)/);
  assert.match(ditTabs, /findPreset\(agentTask\.presetSnapshots, agentTask\.presetId, '流程', 'workflow'\)/);
  assert.match(ditTabs, /agentPresetSets:\s*WorkflowPresetSets/);

  assert.match(app, /cancelAgentTask\(taskId\)/);
  assert.match(app, /progressWriteQueueRef\.current = progressWriteQueueRef\.current\.then/);
  assert.match(app, /await progressWriteQueueRef\.current/);
  assert.match(app, /Math\.max\(previous, update\.progress\)/);
});

test('预览确认码仅可消费一次，绑定会话、版本、命令、参数和实时影响范围', async () => {
  const { previewChange } = await import('../src/lib/desktopBindings.ts');
  const request = { session: 'a', revision: 3, action: 'backup move', args: ['id'] };
  const plan = { paths: ['source'], destinations: ['destination'] };
  for (const change of [{ session: 'b' }, { revision: 4 }, { action: 'model remove' }, { args: ['other'] }]) {
    const { token } = previewChange(request, plan);
    assert.throws(() => previewChange({ ...request, ...change, confirm: token }, plan));
  }
  const preview = previewChange(request, plan);
  assert.throws(() => previewChange({ ...request, confirm: preview.token }, { ...plan, paths: ['other'] }));
  const confirm = previewChange(request, plan).token;
  assert.equal(previewChange({ ...request, confirm }, plan), null);
  assert.throws(() => previewChange({ ...request, confirm }, plan));
});

test('CLI 能力目录逐一对应桌面处理器，所有功能均能导出导入并保留参数', async () => {
  const { PRESET_TYPES, parsePresetImport } = await import('../src/lib/presetStorage.ts');
  const catalog = JSON.parse(await readFile(new URL('../agent-cli/resources/commands.json', import.meta.url), 'utf8'));
  const handlers = await Promise.all(['desktopActions.ts', '../components/VideoPlayer.tsx', '../components/MattingTab.tsx', '../components/UpscaleTab.tsx'].map(path =>
    readFile(new URL('../src/lib/' + path, import.meta.url), 'utf8')));
  assert.deepEqual([...catalog.functions].sort(), [...PRESET_TYPES].sort());
  for (const c of catalog.commands.filter(cmd => cmd.desktop)) {
    assert.ok(handlers.some(s => s.includes(`'${c.name}'`)), c.name);
  }
  for (const type of PRESET_TYPES) {
    const params = { imageScale: 4, videoScale: 2, startSeconds: 2, temporal: false, graph: { nodes: [] } };
    const [imported] = parsePresetImport(JSON.stringify({ type, presets: [{ id: 'x', type, params, name: '样例' }] }), type);
    assert.deepEqual(imported.params, params);
    assert.notEqual(imported.id, 'x');
  }
});
