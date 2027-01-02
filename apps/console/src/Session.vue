<script setup lang="ts">
import { words as section } from "./i18n";
import { allowed } from "./rights";
import type { Session } from "./api";

import { mayLeave, visible } from "./switch";

const words = section("session");

const props = defineProps<{ identity: Session; dirty?: boolean }>();
const emit = defineEmits<{ logout: []; switch: [id: string] }>();

function choose(event: Event) {
  const select = event.target as HTMLSelectElement;
  const dirty = !!props.dirty;
  if (mayLeave(dirty, dirty && window.confirm(words.abandon))) emit("switch", select.value);
  else select.value = props.identity.account!;
}

function leave() {
  const dirty = !!props.dirty;
  if (mayLeave(dirty, dirty && window.confirm(words.leave))) emit("logout");
}
</script>

<template>
  <slot v-if="identity.account" />
  <label v-if="allowed(identity.rights, 'switch')">
    {{ words.account }}
    <select :value="identity.account ?? ''" @change="choose">
      <option v-if="!identity.account" disabled value="">{{ words.account }}</option>
      <option v-for="a in identity.accounts" :key="a.id" :value="a.id" dir="auto">
        {{ visible(a.name) }} ({{ a.id }})
      </option>
    </select>
  </label>
  <button v-if="allowed(identity.rights, 'logout')" type="button" @click="leave">{{ words.logout }}</button>
</template>

<style scoped>
label { min-width: 0; }
select, button { max-width: 100%; min-height: 44px; justify-self: start; font: inherit; }
</style>
