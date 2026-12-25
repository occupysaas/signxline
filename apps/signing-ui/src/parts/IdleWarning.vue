<!-- Warns before the session ends for want of use, and ends it here when it has. -->
<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";

import { answered, getState } from "../api.ts";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import Modal from "./Modal.vue";

const MINUTE = 60_000;

const { state, busy, run, expire } = useSession();
const left = ref(Infinity);
const error = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;

const idle = computed(() => (state.value.idleSeconds ?? 0) * 1000);
/** A very short session has no two minutes to spare. */
const notice = computed(() => (idle.value > 2 * MINUTE ? 2 * MINUTE : idle.value / 2));
const warns = computed(() => left.value <= notice.value);
const timeLeft = computed(() => t(left.value > MINUTE ? "idle.two" : "idle.one"));

// By the clock and not by adding up: the timers of a phone that sleeps stand still.
async function look() {
  clearTimeout(timer);
  if (!idle.value) {
    return;
  }
  const now = answered.value.sent + idle.value - Date.now();
  if (now <= 0) {
    if (busy.value) {
      // That call's answer decides.
      timer = setTimeout(look, 1000);
    } else {
      await expire();
    }
    return;
  }
  left.value = now;
  const next = now > notice.value ? now - notice.value : now > MINUTE ? now - MINUTE : now;
  timer = setTimeout(look, Math.max(next, 1));
}

async function stay() {
  error.value = "";
  await run(getState).catch((e) => (error.value = problemText(e)));
}

watch([answered, idle], look, { immediate: true });
onMounted(() => document.addEventListener("visibilitychange", look));
onBeforeUnmount(() => {
  clearTimeout(timer);
  document.removeEventListener("visibilitychange", look);
});
</script>

<template>
  <Modal v-if="warns" :title="t('idle.title')" urgent @close="stay">
    <p>{{ t("idle.text") }}</p>
    <p aria-live="polite">{{ timeLeft }}</p>
    <template #buttons>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <button type="button" class="main" autofocus :aria-disabled="busy" @click="stay">{{ t("idle.stay") }}</button>
    </template>
  </Modal>
</template>
