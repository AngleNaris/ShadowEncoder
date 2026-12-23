import test from 'node:test';
import assert from 'node:assert/strict';
import { isPresetUiFieldVisible } from '../src/lib/presetUiRules.ts';
import { isAudioVisualPath, isVideoPath } from '../src/lib/mediaExtensions.ts';
import { qualityResult } from '../src/lib/quality.ts';

test('质量抽检独立于编码规范，旧检测字段默认保持可见', () => {
  for (const key of ['blackDetect', 'fpsTol', 'refEncPresetId']) {
    assert.ok(isPresetUiFieldVisible('check', key, {}));
    assert.equal(isPresetUiFieldVisible('check', key, { qualityMode: 'scan' }), false);
  }
  assert.ok(isPresetUiFieldVisible('check', 'recursive', { qualityMode: 'scan' }));
  assert.ok(isAudioVisualPath('独立音轨.wav'));
  assert.equal(isVideoPath('独立音轨.wav'), false);
});

test('CLI 返回报告路径和缺测原因，不标记合格', () => {
  const result = qualityResult([
    { status: 'partial', reportPath: 'r.json', summary: '未测 · 缺模型' },
    { status: 'failed', summary: '未测 · 解码失败' },
  ]);
  assert.deepEqual(result.outputPaths, ['r.json']);
  assert.match(result.detail, /2 项未测或不完整/);
  assert.match(result.detail, /缺模型/);
  assert.doesNotMatch(result.detail, /合格|通过/);
});
