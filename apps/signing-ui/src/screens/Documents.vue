<!-- Keep the heading and the way out even if the content request fails. -->
<script setup lang="ts">
import { ref, shallowRef } from "vue";
import { content, type Content } from "../api.ts";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import PageView from "./PageView.vue";

const { state, background, draft, savedDraft, leave, busy } = useSession();
const shown = shallowRef<Content>();
const view = ref<InstanceType<typeof PageView>>();
const heading = ref<HTMLElement>();
const error = ref("");
const changed = ref(false);
const lost = ref<string[]>([]);

async function load(replaced = false) {
  error.value = "";
  shown.value = undefined;
  heading.value?.focus();
  if (replaced) changed.value = true;
  try {
    const result = await background(content);
    if (!result) return;
    // Never replay an edit against a different document or a changed field.
    if ([...draft.values()].some(change => change.revision !== result.revision)) {
      changed.value = true;
      lost.value = [...draft.values()].map(change => change.label);
      draft.clear();
      savedDraft();
    }
    shown.value = result;
  } catch (e) {
    error.value = problemText(e);
  }
}

async function finishLater() {
  if (view.value) return view.value.proceed(leave);
  if (!draft.size) return leave();
  error.value = t("pages.blocked");
}

defineExpose({ finishLater });
load();
</script>

<template>
  <h1 ref="heading" tabindex="-1">{{ t("pages.title") }}</h1>
  <p v-if="changed" class="error" role="alert">{{ t("pages.changed") }}</p>
  <p v-if="lost.length" class="error">{{ t("pages.unsaved", { fields: lost.join(", ") }) }}</p>
  <PageView v-if="shown" :changed="changed" ref="view" :content="shown" @reload="load(true)" />
  <template v-else>
    <template v-if="error">
      <p class="error" role="alert">{{ error }}</p>
      <button type="button" @click="load()">{{ t("retry") }}</button>
    </template>
    <p v-else>{{ t("wait") }}</p>
    <button v-if="state.step === 'read_only'" type="button" :aria-disabled="busy"
      @click="leave().catch(e => error = problemText(e))">{{ t("close") }}</button>
  </template>
</template>
