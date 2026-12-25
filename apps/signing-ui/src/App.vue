<!-- The screen of the step, and what stays around it. -->
<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from "vue";

import type { Step } from "./api.ts";
import Announcer from "./parts/Announcer.vue";
import DeclineDialog from "./parts/DeclineDialog.vue";
import HelpDialog from "./parts/HelpDialog.vue";
import IdleWarning from "./parts/IdleWarning.vue";
import Shell from "./parts/Shell.vue";
import AccessCode from "./screens/AccessCode.vue";
import Disclosure from "./screens/Disclosure.vue";
import Ended from "./screens/Ended.vue";
import Overview from "./screens/Overview.vue";
import Problem from "./screens/Problem.vue";
import { useSession } from "./session.ts";
import { problemText, t } from "./strings.ts";

const { state, busy, start, leave } = useSession();

const screens: Partial<Record<Step, Component>> = {
  access_code: AccessCode,
  locked: AccessCode,
  disclosure: Disclosure,
  overview: Overview,
  // The pages of the documents come later.
  fields: Problem,
  read_only: Problem,
  problem: Problem,
};

const dialog = ref<"help" | "decline">();
/** Kept here, so that a dialog closed by mistake loses nothing. */
const reason = ref("");
const error = ref("");
const announcement = ref("");

const canLeave = computed(() => ["disclosure", "overview", "fields"].includes(state.value.step));
const ends = computed(() => canLeave.value || ["access_code", "read_only"].includes(state.value.step));

watch(
  // Not at each answer: Stay keeps the step, an open dialog and the focus.
  () => `${state.value.step} ${state.value.problem}`,
  async () => {
    dialog.value = undefined;
    error.value = "";
    await nextTick();
    const heading = document.querySelector<HTMLElement>("main h1");
    heading?.focus();
    announcement.value = heading?.textContent ?? "";
    document.title = t("app.title", { screen: announcement.value });
  },
);

async function finishLater() {
  error.value = "";
  await leave().catch((e) => (error.value = problemText(e)));
}

start();
</script>

<template>
  <Shell :busy="busy">
    <template v-if="state.step === 'opening'">
      <h1>{{ t("opening.title") }}</h1>
      <p>{{ t("wait") }}</p>
    </template>
    <component :is="screens[state.step] ?? Ended" v-else :key="state.step" />
    <div v-if="canLeave" class="others" role="group" :aria-label="t('actions')">
      <button type="button" class="quiet" :aria-disabled="busy" @click="finishLater">{{ t("later") }}</button>
      <button type="button" class="quiet" @click="dialog = 'decline'">{{ t("decline") }}</button>
      <button type="button" class="quiet" @click="dialog = 'help'">{{ t("help") }}</button>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
    </div>
  </Shell>
  <DeclineDialog v-if="dialog === 'decline'" v-model="reason" @close="dialog = undefined" />
  <HelpDialog v-if="dialog === 'help'" @close="dialog = undefined" />
  <IdleWarning v-if="ends" />
  <Announcer :text="announcement" />
</template>

<style scoped>
.others {
  display: flex;
  flex-wrap: wrap;
  gap: 0 1.5rem;
  margin-top: 1.5rem;
  padding-top: 0.5rem;
  border-top: 1px solid var(--border);
}

.others .error {
  flex-basis: 100%;
}
</style>
