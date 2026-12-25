<!-- The sender's name and company, for a list of names and values. -->
<script setup lang="ts">
import type { Sender } from "../api.ts";
import { t } from "../strings.ts";

defineProps<{ sender: Sender }>();
</script>

<template>
  <dt>{{ t("from") }}</dt>
  <dd>
    <div dir="auto">{{ sender.name }}</div>
    <div v-if="sender.company" class="hint" dir="auto">{{ sender.company }}</div>
  </dd>
</template>
