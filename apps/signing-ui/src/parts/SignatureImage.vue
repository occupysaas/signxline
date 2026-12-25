<script setup lang="ts">
import { ref, watchPostEffect } from "vue";
import { signatureImage } from "../api.ts";
import { loadImage } from "../session.ts";

const props = defineProps<{ id: string; alt: string }>();
const image = ref<HTMLImageElement>();
watchPostEffect(cleanup => {
  if (image.value) cleanup(loadImage(image.value, signatureImage(props.id)));
});
</script>

<template>
  <img ref="image" :alt="alt" />
</template>
