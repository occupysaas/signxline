<script setup lang="ts">
import SignatureImage from "../parts/SignatureImage.vue";
import { nextTick, ref, shallowRef } from "vue";
import { ApiError, putSignature } from "../api.ts";
import Modal from "../parts/Modal.vue";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import Draw from "./Draw.vue";
import Type from "./Type.vue";
import Upload from "./Upload.vue";

const props = defineProps<{ which: "signature" | "initials"; count: number; existing?: string }>();
const emit = defineEmits<{ close: []; apply: [id: string] }>();
const { background } = useSession();
const methods = { drawn: Draw, typed: Type, uploaded: Upload };
const method = ref<keyof typeof methods>("typed");
const editor = ref<HTMLFieldSetElement>();
const preview = ref<HTMLCanvasElement>();
const editing = ref(!props.existing);
const ready = shallowRef<Blob>();
let generation = 0;
let font: string | undefined;
const saving = ref(false);
const error = ref("");

async function change() {
  editing.value = true;
  await nextTick();
  editor.value?.querySelector("button")?.focus();
}

// Decode the exact bytes we will post. Edits can finish out of order.
async function show(pending?: Promise<Blob>, face?: string) {
  const request = ++generation;
  ready.value = undefined;
  error.value = "";
  if (!pending) return;
  try {
    const png = await pending;
    if (request !== generation || !preview.value) return;
    const image = await createImageBitmap(png);
    try {
      const canvas = preview.value;
      if (request !== generation || !canvas) return;
      canvas.width = image.width;
      canvas.height = image.height;
      canvas.getContext("2d")!.drawImage(image, 0, 0);
      font = face;
      ready.value = png;
    } finally {
      image.close();
    }
  } catch {
    if (request === generation) {
      error.value = t(method.value === "uploaded" ? "ink.error" : method.value === "typed" ? "ink.visible" : "ink.failed");
    }
  }
}

async function submit() {
  const png = ready.value;
  if (!png || saving.value) return;
  saving.value = true;
  error.value = "";
  try {
    const id = await background(() => putSignature(props.which, png, method.value, font));
    if (id) emit("apply", id);
  } catch (e) {
    error.value = e instanceof ApiError && e.code !== "bad_image" ? problemText(e) : t(method.value === "uploaded" ? "ink.error" : "ink.failed");
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <Modal :title="t(which === 'signature' ? 'field.signHere' : 'field.initialHere')" @close="!saving && emit('close')">
    <p v-if="existing">{{ t(which === 'signature'
      ? (count === 1 ? 'ink.signature' : 'ink.signatures')
      : (count === 1 ? 'ink.initial' : 'ink.initials'), { count: String(count) }) }}</p>
    <template v-if="!editing && existing">
      <SignatureImage :id="existing" :alt="t('ink.current')" />
      <button type="button" @click="change">{{ t("ink.change") }}</button>
    </template>
    <fieldset v-else ref="editor" :disabled="saving" :inert="saving || undefined">
      <button v-for="(_, key) in methods" :key="key" type="button" :aria-pressed="key === method"
        @click="key !== method && (show(), method = key)">{{ t(`ink.${key}`) }}</button>
      <component :is="methods[method]" @preview="show" />
      <div :class="{ drawing: method === 'drawn' }">
        <canvas ref="preview" data-preview :hidden="!ready" :aria-label="t('ink.preview')" />
        <p v-if="method === 'uploaded'">{{ t("ink.check") }}</p>
      </div>
      <button type="button" class="main" :disabled="!ready" @click="submit">{{ t("ink.adopt") }}</button>
    </fieldset>
    <p v-if="error" role="alert">{{ error }}</p>
    <p role="status">{{ saving ? t("wait") : "" }}</p>
    <button type="button" :disabled="saving" @click="emit('close')">{{ t("close") }}</button>
  </Modal>
</template>

<style scoped>
fieldset { margin: 0; padding: 0; border: none; min-width: 0; }
fieldset > button:not(.main) { margin: 0 0.5rem 0.75rem 0; }
[data-preview] { margin-top: 0.75rem; }
fieldset > .main { display: block; margin: 0.75rem 0; }
/* Keep the pad still when the preview disappears at the start of a stroke. */
.drawing { height: 6rem; text-align: center; }
.drawing canvas { max-height: 100%; }
canvas, img { max-width: 100%; background: white; }
button[aria-pressed=true] { text-decoration: underline; font-weight: bold; box-shadow: inset 0 0 0 2px var(--accent); }
</style>
