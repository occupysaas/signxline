<!-- The account's text on signing electronically. Only a text that is shown can be accepted. -->
<script setup lang="ts">
import { ref } from "vue";

import { ApiError, accept, disclosure, type Disclosure } from "../api.ts";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";

const { busy, run } = useSession();
const shown = ref<Disclosure>();
const changed = ref(false);
const error = ref("");
const heading = ref<HTMLElement>();

async function load() {
  error.value = "";
  await run(async () => {
    shown.value = await disclosure();
  }).catch((e) => (error.value = problemText(e)));
}

async function agree({ hash }: Disclosure) {
  error.value = "";
  changed.value = false;
  try {
    await run(() => accept(hash));
  } catch (e) {
    if (!(e instanceof ApiError) || e.code !== "conflict") {
      error.value = problemText(e);
      return;
    }
    shown.value = undefined;
    await load();
    changed.value = shown.value !== undefined;
    // The start of the new text.
    heading.value?.focus();
  }
}

load();
</script>

<template>
  <h1 ref="heading" tabindex="-1">{{ t("disclosure.title") }}</h1>
  <template v-if="shown">
    <p v-if="changed" class="error" role="alert">{{ t("disclosure.changed") }}</p>
    <p>{{ t("disclosure.text", { company: shown.company }) }}</p>
    <div class="given" :lang="shown.language" dir="auto">{{ shown.text }}</div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <button type="button" class="main" :aria-disabled="busy" @click="agree(shown)">
      {{ t("disclosure.accept") }}
    </button>
  </template>
  <template v-else-if="error">
    <p class="error" role="alert">{{ error }}</p>
    <button type="button" class="main" :aria-disabled="busy" @click="load">{{ t("retry") }}</button>
  </template>
  <p v-else>{{ t("wait") }}</p>
</template>
