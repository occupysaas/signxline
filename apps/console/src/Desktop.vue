<script setup lang="ts">
import { words as section } from "./i18n";
import { onMounted, onUnmounted, ref } from "vue";
import { desktop, keyRequest, LostSession, type Desktop } from "./api";
import { visible } from "./switch";

const words = section("desktop");

const emit = defineEmits<{ lost: []; close: [] }>();
const info = ref<Desktop>();
const failed = ref(false);
const heading = ref<HTMLElement>();
// The console and the login answer on the same host, and the app asks for that one.
const address = location.origin;
let active = true;

async function load() {
  failed.value = false;
  // The button that was pressed is gone.
  heading.value?.focus();
  try {
    const answer = await desktop();
    if (active) info.value = answer;
  } catch (error) {
    if (!active) return;
    if (error instanceof LostSession) emit("lost");
    else failed.value = true;
  }
}
async function make({ callbacks, scope }: Desktop) {
  // The list tells whether it was made, also when the answer is lost.
  info.value = undefined;
  try {
    await keyRequest("", "POST", { name: words.desktopApp, redirectUris: callbacks, scopes: [scope] });
  } catch (error) {
    if (!active) return;
    if (error instanceof LostSession) return emit("lost");
    failed.value = true;
    return heading.value?.focus();
  }
  if (active) await load();
}
onMounted(load);
onUnmounted(() => { active = false; });
</script>

<template>
  <section>
    <h2 ref="heading" tabindex="-1">{{ words.connectTheDesktopApp }}</h2>
    <p v-if="failed" role="alert">{{ words.failed }} <button @click="load">{{ words.tryAgain }}</button></p>
    <p v-else-if="!info" role="status">{{ words.loading }}</p>
    <template v-else-if="info.keys.length">
      <p>{{ words.instructions }}</p>
      <dl>
        <dt>{{ words.serverAddress }}</dt>
        <dd><code>{{ address }}</code></dd>
        <template v-for="key in info.keys" :key="key.id">
          <dt>{{ words.integrationKey }}<template v-if="info.keys.length > 1"> “<bdi>{{ visible(key.name) }}</bdi>”</template></dt>
          <dd><code>{{ key.id }}</code></dd>
        </template>
      </dl>
      <p v-if="info.keys.length > 1">{{ words.anyKey }}</p>
      <p>{{ words.keyHint }}</p>
    </template>
    <template v-else-if="info.admin">
      <p>{{ words.noKey }}</p>
      <button @click="make(info)">{{ words.makeTheKey }}</button>
    </template>
    <p v-else>{{ words.unavailable }}</p>
    <button @click="emit('close')">{{ words.backToEnvelopes }}</button>
  </section>
</template>

<style scoped>
code { user-select: all; overflow-wrap: anywhere; }
dt { font-weight: 600; }
dd { margin: 0 0 0.75rem; }
</style>
