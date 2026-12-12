// 双向透明通道与抠图共享控件：分段切换、可视化 4 方向拼接选择器、编码/转码预设选择器
import React, { useMemo } from 'react';
import * as ui from './ui';
import { usePresets } from './presetSystem';
import {
  ALPHA_LAYOUT_OPTIONS,
  COMPOSE_LAYOUT_OPTIONS,
  formatSelectionKey,
  matchEncodePresetToAlphaFormat,
  presetSelectionKey,
  type AlphaCapabilities,
  type AlphaDirection,
  type AlphaLayout,
} from '../lib/alpha';

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
  title?: string;
}

export function SegmentedSwitch<T extends string>({
  value,
  options,
  onChange,
  disabled = false,
  ariaLabel,
  compact = false,
}: {
  value: T;
  options: readonly SegmentedOption<T>[];
  onChange: (next: T) => void;
  disabled?: boolean;
  ariaLabel: string;
  compact?: boolean;
}) {
  return (
    <div
      className={`se-segmented${compact ? ' is-compact' : ''}`}
      role="radiogroup"
      aria-label={ariaLabel}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={active}
            className={`se-segmented-btn${active ? ' is-active' : ''}`}
            disabled={disabled || option.disabled}
            title={option.title}
            onClick={() => onChange(option.value)}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}

/** 4 方向拼接布局微图示（直角零圆角，无 rx） */
function LayoutDiagram({
  orientation,
  alphaFirst,
}: {
  orientation: 'vertical' | 'horizontal';
  alphaFirst: boolean;
}) {
  const firstAlpha = alphaFirst;
  if (orientation === 'vertical') {
    return (
      <span className="se-alpha-diagram is-vertical" aria-hidden="true">
        <span className={firstAlpha ? 'is-alpha' : 'is-rgb'}>{firstAlpha ? 'A' : 'RGB'}</span>
        <span className={firstAlpha ? 'is-rgb' : 'is-alpha'}>{firstAlpha ? 'RGB' : 'A'}</span>
      </span>
    );
  }
  return (
    <span className="se-alpha-diagram is-horizontal" aria-hidden="true">
      <span className={firstAlpha ? 'is-alpha' : 'is-rgb'}>{firstAlpha ? 'A' : 'RGB'}</span>
      <span className={firstAlpha ? 'is-rgb' : 'is-alpha'}>{firstAlpha ? 'RGB' : 'A'}</span>
    </span>
  );
}

export function AlphaLayoutPicker({
  value,
  onChange,
  disabled = false,
  order = 'decompose',
  ariaLabel = '拼接方向',
}: {
  value: AlphaLayout;
  onChange: (next: AlphaLayout) => void;
  disabled?: boolean;
  order?: 'compose' | 'decompose';
  ariaLabel?: string;
}) {
  const items = order === 'compose' ? COMPOSE_LAYOUT_OPTIONS : ALPHA_LAYOUT_OPTIONS;
  return (
    <div className="se-alpha-layout-grid" role="radiogroup" aria-label={ariaLabel}>
      {items.map((item) => {
        const active = item.value === value;
        return (
          <button
            key={item.value}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={disabled}
            className={`se-alpha-layout-card${active ? ' is-active' : ''}`}
            title={item.label}
            onClick={() => onChange(item.value)}
          >
            <LayoutDiagram orientation={item.orientation} alphaFirst={item.alphaFirst} />
            <span className="se-alpha-layout-label">{item.shortLabel}</span>
          </button>
        );
      })}
    </div>
  );
}

export function AlphaEncodingSelect({
  kind,
  value,
  capabilities,
  onChange,
  disabled = false,
  allowFollowRgb = false,
}: {
  kind: AlphaDirection;
  value: string;
  capabilities: AlphaCapabilities;
  onChange: (next: string) => void;
  disabled?: boolean;
  allowFollowRgb?: boolean;
}) {
  const { presets: encodePresets } = usePresets('encode');

  const options = useMemo<ui.ComboBoxOption[]>(() => {
    const list = kind === 'compose' ? capabilities.compose : capabilities.decompose;
    const out: ui.ComboBoxOption[] = [];
    if (allowFollowRgb) {
      out.push({
        label: '跟随 RGB 编码',
        value: 'follow',
        tags: ['默认'],
        group: '遮罩策略',
      });
    }
    for (const fmt of list) {
      const tags: string[] = [];
      if (kind === 'decompose' && fmt.id === 'prores422hq') {
        tags.push('TV');
      }
      out.push({
        label: fmt.label,
        value: formatSelectionKey(fmt.id),
        tags: tags.length > 0 ? tags : undefined,
        description: `${fmt.videoCodec} · ${fmt.pixelFormat}`,
        group: '内置编码',
      });
    }
    for (const preset of encodePresets) {
      const matched = matchEncodePresetToAlphaFormat(preset.params, kind, capabilities);
      if (matched.compatible) {
        out.push({
          label: preset.name,
          value: presetSelectionKey(preset.id),
          tags: [matched.format.container.toUpperCase(), '转码预设'],
          group: '已有转码预设',
        });
      } else {
        out.push({
          label: preset.name,
          value: presetSelectionKey(preset.id),
          tags: ['不兼容'],
          disabled: true,
          description: matched.reason,
          group: '已有转码预设',
        });
      }
    }
    return out;
  }, [allowFollowRgb, capabilities, encodePresets, kind]);

  return (
    <ui.ComboBox
      value={value}
      options={options}
      onChange={(next) => onChange(String(next))}
      disabled={disabled}
      placeholder="选择编码格式或转码预设"
    />
  );
}
