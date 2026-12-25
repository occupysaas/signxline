<script setup lang="ts">
import { ref } from "vue";
import { ApiError, putSignature, signatureImage } from "../api.ts";
import Modal from "../parts/Modal.vue";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import Draw from "./Draw.vue";
import Type from "./Type.vue";
import Upload from "./Upload.vue";

const props = defineProps<{ which: "signature" | "initials"; existing?: string }>();
const emit = defineEmits<{ close: []; apply: [id: string] }>();
const { background } = useSession();
const methods = { drawn: Draw, typed: Type, uploaded: Upload };
const method = ref<keyof typeof methods>("typed");
const editor = ref<{ png(): Blob | Promise<Blob>; font?: string }>();
const editing = ref(!props.existing);
const ready = ref(false);
const saving = ref(false);
const error = ref("");

async function submit() {
  if (!ready.value || saving.value) return;
  saving.value = true;
  error.value = "";
  try {
    const font = editor.value!.font;
    const png = await editor.value!.png();
    if (!editor.value) return;
    const id = await background(() => putSignature(props.which, png, method.value, font));
    if (id) emit("apply", id);
  } catch (e) {
    error.value = e instanceof ApiError && e.code !== "bad_image" ? problemText(e) : t("ink.error");
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <Modal :title="t(which === 'signature' ? 'field.signHere' : 'field.initialHere')" @close="!saving && emit('close')">
    <template v-if="!editing && existing">
      <img :src="signatureImage(existing)" :alt="t('ink.current')" />
      <button type="button" @click="editing = true">{{ t("ink.change") }}</button>
    </template>
    <fieldset v-else :disabled="saving" :inert="saving || undefined">
      <button v-for="(_, key) in methods" :key="key" type="button" :aria-pressed="key === method"
        @click="key !== method && (ready = false, error = '', method = key)">{{ t(`ink.${key}`) }}</button>
      <component :is="methods[method]" ref="editor" @ready="ready = $event" />
      <button type="button" class="main" :disabled="!ready" @click="submit">{{ t("ink.adopt") }}</button>
    </fieldset>
    <p v-if="error" role="alert">{{ error }}</p>
    <p role="status">{{ saving ? t("wait") : "" }}</p>
    <button type="button" :disabled="saving" @click="emit('close')">{{ t("close") }}</button>
  </Modal>
</template>

<style scoped>
fieldset { margin: 0; padding: 0; border: none; min-width: 0; }
img { max-width: 100%; background: white; }
button[aria-pressed=true] { text-decoration: underline; font-weight: bold; }
</style>
