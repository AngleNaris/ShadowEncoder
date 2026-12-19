export const WORKFLOW_ACTION_LABELS = {
  backup: 'DIT · 备份',
  transcode: '批量 · 转码',
  mix: '批量 · 混音',
  check: '批量 · 检测',
  screenshot: '导出 · 截图',
  segment: '导出 · 截取',
  sequence: '导出 · 序列帧',
  gif: '导出 · GIF',
  webp: '导出 · WebP',
  upscale: '图像与视频 · 超分',
  matting: '图像与视频 · 抠图',
  alpha: '图像与视频 · 透明通道',
} as const;

export const WORKFLOW_ACTIONS = Object.keys(WORKFLOW_ACTION_LABELS) as WorkflowActionKind[];

export type WorkflowActionKind = keyof typeof WORKFLOW_ACTION_LABELS;
