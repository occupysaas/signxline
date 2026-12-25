import { computed, getCurrentScope, onScopeDispose, reactive, ref } from "vue";

import { ApiError, saveValue, type Content, type Field, type Value } from "../api.ts";
import { useSession, type Draft } from "../session.ts";
import { t } from "../strings.ts";
import { filled, fixed, label, order, valid } from "./order.ts";

type Status = "saved" | "saving" | "unsaved" | "invalid";

export function useFields(content: Content, draft: Draft = new Map()) {
  const { background, savedDraft } = useSession();
  const fields = [...content.fields].sort(order);
  const required = fields.filter(f => f.required && !fixed(f));
  const values = reactive<Record<string, Value | null>>({});
  const status = reactive<Record<string, Status>>({});
  const failed = reactive(new Set<string>());
  const byId = new Map(fields.map(f => [f.id, f]));
  const seq: Record<string, number> = {};
  const running = new Map<string, Promise<void>>();
  const timers = new Map<string, ReturnType<typeof setTimeout>>();
  const delays = new Map<string, number>();
  const warning = ref("");
  const confirmed = ref(false);
  const waiting = ref(false);
  let disposed = false;

  for (const field of fields) {
    const { id } = field;
    values[id] = content.values[id]?.value ?? null;
    seq[id] = content.values[id]?.seq ?? 0;
    status[id] = fixed(field) || valid(field, values[id]) ? "saved" : "invalid";
  }

  function missing(f: Field) {
    return status[f.id] === "invalid" || (f.kind === "list" ? values[f.id] === null : !filled(values[f.id]));
  }

  function next(from?: Field | string) {
    const id = typeof from === "string" ? from : from?.id;
    const start = fields.findIndex(f => f.id === id) + 1;
    return [...fields.slice(start), ...fields.slice(0, start)]
      .find(f => !fixed(f) && (f.required || status[f.id] === "invalid") && missing(f)) ?? null;
  }

  function cancel(id: string) {
    clearTimeout(timers.get(id));
    timers.delete(id);
  }

  function set(id: string, value: Value | null, incomplete = false) {
    const field = byId.get(id);
    if (!field || fixed(field) || disposed || waiting.value) return;
    cancel(id);
    warning.value = "";
    failed.delete(id);
    values[id] = value;
    status[id] = !incomplete && valid(field, value) ? "unsaved" : "invalid";
    draft.set(id, { value, incomplete, seq: seq[id], label: label(field), revision: content.revision });
  }

  function retry(id: string) {
    const seconds = delays.get(id) ?? 1;
    delays.set(id, Math.min(30, seconds * 2));
    timers.set(id, setTimeout(() => save(id), seconds * 1000));
  }

  // An edit replaces the entry, so an old answer can never acknowledge a newer value.
  async function send(id: string) {
    while (!disposed && status[id] === "unsaved") {
      const change = draft.get(id)!;
      status[id] = "saving";
      change.seq = ++seq[id];
      try {
        const saved = await background(async () => {
          await saveValue(id, change.seq, change.value);
          return true;
        });
        if (!saved || disposed) return;
        delays.delete(id);
        if (draft.get(id) === change) {
          failed.delete(id);
          savedDraft();
          confirmed.value = true;
          status[id] = "saved";
          draft.delete(id);
          if (!draft.size) warning.value = "";
        }
      } catch (e) {
        if (disposed) return;
        if (e instanceof ApiError && e.code === "behind" && e.seq != null) {
          seq[id] = Math.max(seq[id], e.seq);
          if (draft.get(id) === change) status[id] = "unsaved";
          continue;
        }
        if (draft.get(id) !== change) continue;
        if (e instanceof ApiError && e.code === "invalid_value") {
          status[id] = "invalid";
        } else {
          status[id] = "unsaved";
          failed.add(id);
          retry(id);
        }
        return;
      }
    }
  }

  function save(id: string) {
    cancel(id);
    if (running.has(id)) return running.get(id);
    if (status[id] !== "unsaved" || disposed) return;
    const request = send(id).finally(() => running.delete(id));
    running.set(id, request);
    return request;
  }

  async function flush() {
    await Promise.all([...draft.keys()].map(save));
    return !disposed && draft.size === 0;
  }

  // Finish, Finish later and the mode switch all cross the same boundary.
  async function proceed(action: () => unknown) {
    if (waiting.value) return;
    waiting.value = true;
    warning.value = "";
    try {
      if (await flush()) await action();
      else warning.value = t("pages.blocked");
    } finally {
      waiting.value = false;
    }
  }

  function online() {
    for (const id of timers.keys()) save(id);
  }

  if (getCurrentScope()) {
    window.addEventListener("online", online);
    onScopeDispose(() => {
      disposed = true;
      window.removeEventListener("online", online);
      timers.forEach(timer => clearTimeout(timer));
    });
  }

  for (const [id, change] of draft) {
    seq[id] = Math.max(seq[id], change.seq);
    set(id, change.value, change.incomplete);
    save(id);
  }

  return reactive({
    fields, values, status, failed, set, save, next, flush, proceed, warning, waiting, confirmed,
    total: required.length,
    done: computed(() => required.filter(f => !missing(f)).length),
  });
}

export type Fields = ReturnType<typeof useFields>;
