<!-- What all screens have around them. The screens come into the slot. -->
<script setup lang="ts">
import { t } from "../strings.ts";

defineProps<{ busy?: boolean }>();
</script>

<template>
  <header class="top">
    <span>{{ t("app.name") }}</span>
    <!-- Always there: a screen reader reads what changes in it. -->
    <span class="wait" role="status">{{ busy ? t("wait") : "" }}</span>
  </header>
  <main>
    <slot />
  </main>
</template>
