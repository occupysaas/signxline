<script setup lang="ts">
import { t } from "../strings.ts";
defineProps<{ simple: boolean; busy: boolean }>();
const emit = defineEmits<{ switch: [] }>();
</script>

<template>
  <button type="button" :aria-disabled="busy" @click="!busy && emit('switch')">
    {{ t(simple ? "mode.document" : "mode.simple") }}
  </button>
</template>
