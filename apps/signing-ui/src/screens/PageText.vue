<script setup lang="ts">
import { ref, useId } from "vue";
import { pageText } from "../api.ts";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";

const props = defineProps<{ document: number; page: number; hasText: boolean }>();
const { background } = useSession();
const id = useId();
const shown = ref(false);
const text = ref<string>();
const error = ref("");
const loading = ref(false);

async function load() {
  if (loading.value || text.value !== undefined) return;
  loading.value = true;
  error.value = "";
  try {
    text.value = (await background(() => pageText(props.document, props.page)))?.text;
  } catch (e) {
    error.value = problemText(e);
  } finally {
    loading.value = false;
  }
}
</script>

<template>
  <template v-if="hasText">
    <button type="button" class="quiet" :aria-expanded="shown" :aria-controls="id"
      @click="shown = !shown; if (shown) load()">{{ t("pages.text") }}</button>
    <div v-show="shown" :id="id">
      <template v-if="error">
        <p class="error" role="alert">{{ error }}</p>
        <button type="button" @click="load">{{ t("retry") }}</button>
      </template>
      <p v-else-if="loading" role="status">{{ t("wait") }}</p>
      <div v-else-if="shown" class="given" dir="auto">{{ text || t("pages.scan") }}</div>
    </div>
  </template>
  <p v-else>{{ t("pages.scan") }}</p>
</template>
