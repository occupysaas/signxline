<!-- A dialog above the page, for as long as it is in the template. The browser keeps the
     focus inside. Escape asks to close it. -->
<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, onUnmounted, ref, useId } from "vue";

import { useSession } from "../session.ts";
import { t } from "../strings.ts";

defineProps<{
  title: string;
  /** It needs an answer now: its text is read out at once. */
  urgent?: boolean;
}>();
const emit = defineEmits<{ close: [] }>();
const { busy } = useSession();
const dialog = ref<HTMLDialogElement>();
const heading = ref<HTMLElement>();
const id = useId();
let before: Element | null;
let ending = false;

function show(it: HTMLDialogElement) {
  if (it.showModal) {
    it.showModal();
  } else {
    // Safari before 15.4.
    it.setAttribute("open", "");
  }
}

// A browser closes a dialog at the second Escape, whatever the page says.
async function closed() {
  if (ending) {
    return;
  }
  emit("close");
  await nextTick();
  if (dialog.value && !dialog.value.open) {
    show(dialog.value);
  }
}

onMounted(() => {
  before = document.activeElement;
  show(dialog.value!);
  (dialog.value!.querySelector<HTMLElement>("[autofocus]") ?? heading.value!).focus();
});
onBeforeUnmount(() => {
  ending = true;
  dialog.value?.close?.();
});
onUnmounted(() => {
  if (before instanceof HTMLElement && before.isConnected) {
    before.focus();
  }
});
</script>

<template>
  <dialog
    ref="dialog"
    :role="urgent ? 'alertdialog' : undefined"
    :aria-labelledby="`${id}-title`"
    :aria-describedby="urgent ? `${id}-text` : undefined"
    aria-modal="true"
    @cancel.prevent="emit('close')"
    @close="closed"
  >
    <h2 :id="`${id}-title`" ref="heading" tabindex="-1">{{ title }}</h2>
    <div :id="`${id}-text`"><slot /></div>
    <slot name="buttons" />
    <!-- That of the page is behind the dialog. -->
    <p class="wait" role="status">{{ busy ? t("wait") : "" }}</p>
  </dialog>
</template>

<style scoped>
dialog {
  width: min(32rem, 100% - 2rem);
  max-height: calc(100% - 2rem);
  overflow: auto;
  padding: 1rem;
  border: 1px solid var(--border);
  border-radius: 0.5rem;
  background: var(--background);
  color: var(--text);
}

.wait {
  /* Nothing jumps when it comes. */
  min-height: 1.5rem;
  margin-bottom: 0;
}

dialog::backdrop {
  background: #000000aa;
}
</style>
