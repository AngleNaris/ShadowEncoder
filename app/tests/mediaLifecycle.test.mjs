import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { currentAgentTask, requireTranscodeOutput, trackSubscriptions } from '../src/lib/agentTaskBridge.ts';
import { probeWorkflowAssets } from '../src/lib/workflowGraph.ts';

test('全部转码失败保留首个错误，部分成功保留可用输出，取消单独处理', () => {
  const result = { completed: 0, failed: 2, canceled: false, items: [{ error: 'NVENC 初始化失败' }] };
  assert.throws(() => requireTranscodeOutput(result), /NVENC 初始化失败/);
  assert.throws(() => requireTranscodeOutput({ ...result, canceled: true }), /取消/);
  assert.doesNotThrow(() => requireTranscodeOutput({ ...result, completed: 1 }));
  assert.throws(() => requireTranscodeOutput({ ...result, items: [], failed: 0 }), /未产生输出/);
});

test('较旧快照不得覆盖取消状态或重新认领已结束的任务', () => {
  const tasks = [{ id: 'old', status: 'completed' }, { id: 'job', status: 'cancel_requested' }];
  assert.equal(currentAgentTask({ sequence: 4, tasks }, 4), tasks[1]);
  assert.equal(currentAgentTask({ sequence: 3, tasks }, 4), undefined);
  assert.equal(currentAgentTask({ sequence: 5, tasks: tasks.slice(0, 1) }, 4), null);
});

test('订阅失败不影响另一路释放，卸载后才就绪的监听也被释放', async t => {
  const logged = t.mock.method(console, 'error', () => {});
  let releases = 0;
  const late = Promise.withResolvers();
  const release = () => { releases++; };
  const dispose = trackSubscriptions([Promise.resolve(release), Promise.reject(new Error('listen')), late.promise]);
  await new Promise(resolve => setImmediate(resolve));
  dispose();
  assert.equal(releases, 1);
  late.resolve(release);
  await late.promise;
  assert.equal(releases, 2);
  assert.equal(logged.mock.callCount(), 1);
});

test('流程探测限制并发，取消后停止取新条目，保留原索引', async () => {
  const assets = Array.from({ length: 80 }, (_, index) => ({ index }));
  let active = 0;
  let peak = 0;
  const seen = [];
  await probeWorkflowAssets(assets, () => seen.length >= 9, async (asset, index) => {
    assert.equal(asset.index, index);
    seen.push(index);
    peak = Math.max(peak, ++active);
    await new Promise(resolve => setImmediate(resolve));
    active--;
  });
  assert.equal(peak, 4);
  assert.equal(active, 0);
  assert.deepEqual(seen, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
});

function load(source, context) {
  const exports = {};
  const compiled = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } });
  vm.runInNewContext(compiled.outputText, { exports, ...context });
  return exports;
}

test('媒体信息只合并在途请求，替换同路径文件后重新读取，预览支持二进制与旧响应', async () => {
  const source = readFileSync(new URL('../src/lib/ffmpeg.ts', import.meta.url), 'utf8');
  let calls = 0;
  const buffers = [Uint8Array.of(1, 255).buffer, [1, 255]];
  const invoke = async command => {
    if (command === 'read_media_file') return buffers.shift();
    if (++calls === 2) throw new Error('临时失败');
    return { streams: [{ codec_type: 'video', width: calls }] };
  };
  const api = load(source, { require: () => ({ invoke }) });
  const first = api.getVideoInfo('D:/Clip.mp4');
  assert.equal(first, api.getVideoInfo('d:\\clip.mp4'));
  assert.equal((await first).width, 1);
  await assert.rejects(api.getVideoInfo('D:/Clip.mp4'), /临时失败/);
  assert.equal((await api.getVideoInfo('D:/Clip.mp4')).width, 3);
  for (let i = 0; i < 2; i++) assert.deepEqual([...await api.readMediaFile('clip')], [1, 255]);
});

test('停止命令未返回时不允许新一轮占用窗口，返回后可重启', async () => {
  const tabs = readFileSync(new URL('../src/components/tabs.tsx', import.meta.url), 'utf8');
  const source = tabs.slice(tabs.indexOf('function useTaskRunnerState()'), tabs.indexOf('type TaskRunner ='));
  const stop = Promise.withResolvers();
  const job = Promise.withResolvers();
  const hook = load('export ' + source, {
    useRef: current => ({ current }), useState: state => [state, () => {}],
    useEffect: () => {}, useCallback: callback => callback,
    activeTaskId: 0, cancelFfmpeg: () => stop.promise,
  }).useTaskRunnerState();
  const running = hook.start(() => job.promise);
  const stopping = hook.cancel();
  job.resolve();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal((await hook.start(async () => {})).status, 'failed');
  stop.resolve(true);
  await stopping;
  assert.equal((await running).status, 'canceled');
  assert.equal((await hook.start(async () => {})).status, 'completed');
});

test('生产转码路径保留扩展名推断，窗口销毁与两处转码入口均接入清理和终态检查', () => {
  const rust = readFileSync(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8');
  const transcode = rust.slice(rust.indexOf('fn transcode_blocking('), rust.indexOf('fn mix_blocking('));
  assert.match(transcode, /MediaOutput::claim/);
  assert.doesNotMatch(transcode, /output_args\.push\(ext\.to_string\(\)\)/);
  assert.match(rust, /WindowEvent::Destroyed[\s\S]{0,100}cancel_window_tasks\(window\.clone\(\)\)/);
  assert.match(rust, /async fn cancel_ffmpeg[\s\S]{0,260}run_blocking\(move \|\| cancel_window_tasks\(window\)\)/);
  const tabs = readFileSync(new URL('../src/components/tabs.tsx', import.meta.url), 'utf8');
  assert.equal(tabs.match(/requireTranscodeOutput\(result\)/g)?.length, 2);
});
