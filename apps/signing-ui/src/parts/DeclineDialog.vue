<!-- Declining needs a reason, and can't be undone. -->
<script setup lang="ts">
import { ref } from "vue";

import { decline } from "../api.ts";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import Modal from "./Modal.vue";

const LONGEST = 1000;

const reason = defineModel<string>({ required: true });
const emit = defineEmits<{ close: [] }>();
const { busy, run } = useSession();
/** What is wrong with the reason itself. */
const wrong = ref("");
const error = ref("");
const field = ref<HTMLTextAreaElement>();

// While the call runs, its answer has to be seen.
function close() {
  if (!busy.value) {
    emit("close");
  }
}

async function send() {
  if (busy.value) {
    return;
  }
  wrong.value = error.value = "";
  const given = reason.value.trim();
  // Characters as the server counts them, not UTF-16 units.
  const over = [...given].length - LONGEST;
  if (!given || over > 0) {
    wrong.value = given ? t("decline.long", { count: `${over}` }) : t("decline.empty");
    field.value?.focus();
    return;
  }
  await run(async () => {
    const result = await decline(given);
    return result.redirect && !result.step ? { ...result, step: "declined" as const } : result;
  }).catch((e) => (error.value = problemText(e)));
}
</script>

<template>
  <Modal :title="t('decline.title')" @close="close">
    <form novalidate @submit.prevent="send">
      <p>{{ t("decline.text") }}</p>
      <label for="reason">{{ t("decline.label") }}</label>
      <p id="reason-hint" class="hint">{{ t("decline.hint") }}</p>
      <textarea
        id="reason"
        ref="field"
        v-model="reason"
        rows="4"
        dir="auto"
        :readonly="busy"
        :aria-invalid="wrong ? true : undefined"
        :aria-describedby="wrong ? 'reason-wrong reason-hint' : 'reason-hint'"
      ></textarea>
      <p v-if="wrong" id="reason-wrong" class="error" role="alert">{{ wrong }}</p>
      <p v-if="error" class="error" role="alert">{{ error }}</p>
      <div class="buttons">
        <button type="submit" class="main danger" :aria-disabled="busy">{{ t("decline.send") }}</button>
        <button type="button" class="second" :aria-disabled="busy" @click="close">{{ t("back") }}</button>
      </div>
    </form>
  </Modal>
</template>
