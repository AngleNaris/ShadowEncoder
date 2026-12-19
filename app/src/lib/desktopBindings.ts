import type { PresetType } from './presetStorage';

export const panels = new Map<PresetType, {
  params?: Record<string, unknown>;
  saveIssue?: string;
  apply: (id: string) => void;
}>();

type PanelCommand = (action: string, args: string[]) => unknown;
export const mediaPanels: Partial<Record<'upscale' | 'matting', PanelCommand>> = {};

export const player: { command?: (action: string, args: string[]) => unknown } = {};

// Recompute impact before spending a token. A failed confirmation also consumes it.
const pending = new Map<string, { signature: string; expires: number }>();
export function previewDate(token?: string) {
  const entry = token && pending.get(token);
  return entry ? new Date(entry.expires - 300000) : new Date();
}

export function previewChange(request: {
  session: string; action: string; args: string[]; revision?: number; confirm?: string;
}, impact: unknown) {
  const now = Date.now();
  const { session, action, args, revision, confirm } = request;
  const signature = JSON.stringify([session, action, args, revision, impact]);
  for (const [key, entry] of pending) if (entry.expires <= now) pending.delete(key);
  if (confirm != null) {
    const entry = pending.get(confirm);
    pending.delete(confirm);
    if (entry?.signature !== signature) throw new Error('确认码无效、已过期或影响范围变化，请重新预览');
    return null;
  }
  const token = crypto.randomUUID();
  const expires = now + 300000;
  pending.set(token, { signature, expires });
  return { requiresConfirmation: true, impact, token, expires };
}
