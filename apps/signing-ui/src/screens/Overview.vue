<!-- Who sent what. Continue tells the sender that it was opened. -->
<script setup lang="ts">
import { computed, ref } from "vue";

import { goOn } from "../api.ts";
import SenderLines from "../parts/SenderLines.vue";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";

const { state, busy, run } = useSession();
const error = ref("");
const envelope = computed(() => state.value.envelope);
const pictures = computed(() => envelope.value?.documents.some((one) => one.withoutText?.length));

async function next() {
  error.value = "";
  await run(goOn).catch((e) => (error.value = problemText(e)));
}
</script>

<template>
  <h1 tabindex="-1">{{ t("overview.title") }}</h1>
  <dl>
    <SenderLines v-if="state.sender" :sender="state.sender" />
    <template v-if="envelope?.subject.trim()">
      <dt>{{ t("overview.subject") }}</dt>
      <dd dir="auto">{{ envelope.subject }}</dd>
    </template>
    <template v-if="envelope?.message.trim()">
      <dt>{{ t("overview.message") }}</dt>
      <dd class="given" dir="auto">{{ envelope.message }}</dd>
    </template>
  </dl>
  <h2>{{ t("overview.documents") }}</h2>
  <ul>
    <li v-for="one in envelope?.documents" :key="one.id">
      <div dir="auto">{{ one.name }}</div>
      <div v-if="one.pages" class="hint">
        {{ one.pages === 1 ? t("overview.page") : t("overview.pages", { count: `${one.pages}` }) }}
      </div>
      <div v-if="one.withoutText?.length">
        {{ t("overview.no_text", { pages: one.withoutText.join(", ") }) }}
      </div>
    </li>
  </ul>
  <p v-if="pictures">{{ t("overview.no_text_help") }}</p>
  <p>{{ t("overview.next") }}</p>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
  <button type="button" class="main" :aria-disabled="busy" @click="next">{{ t("continue") }}</button>
</template>
