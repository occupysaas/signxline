<!-- Tells a screen reader what has changed. The region is there from the start: a new one
     isn't read. -->
<script setup lang="ts">
defineProps<{ text: string }>();
</script>

<template>
  <div class="only-read" role="status">{{ text }}</div>
</template>

<style scoped>
.only-read {
  position: absolute;
  width: 1px;
  height: 1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}
</style>
