<!-- What all screens have around them. The screens come into the slot. -->
<script setup lang="ts">
import { t } from "../strings.ts";

defineProps<{ busy?: boolean }>();
</script>

<template>
  <header class="top">
    <span>{{ t("app.name") }}</span>
    <span v-if="busy" class="wait">{{ t("wait") }}</span>
  </header>
  <main>
    <slot />
  </main>
</template>
