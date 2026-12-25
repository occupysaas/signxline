<script setup lang="ts">
import { computed, onMounted, ref, watch } from "vue";
import type { Content, Field } from "../api.ts";
import FieldControl from "../fields/FieldControl.vue";
import { label, pageName } from "../fields/order.ts";
import type { Fields } from "../fields/store.ts";
import { t } from "../strings.ts";

const props = defineProps<{ field: Field; fields: Fields; content: Content; readonly: boolean; busy: boolean }>();
const emit = defineEmits<{ show: []; adopt: [field: Field]; back: [] }>();
const card = ref<HTMLElement>();
const place = computed(() => props.field.places[0]);
const documentName = (id: number) => props.content.documents.find(d => d.id === id)?.name;
const name = computed(() => documentName(place.value.document));

function focus() {
  const control = card.value?.querySelector<HTMLElement>("input:not([disabled]), textarea:not([disabled]), select:not([disabled]), button:not([disabled]), output");
  (control ?? card.value)?.focus();
}
defineExpose({ focus });
onMounted(focus);
watch(() => props.field, focus, { flush: "post" });
</script>

<template>
  <section ref="card" class="card" :data-field="field.id" tabindex="-1">
    <h2>{{ label(field) }}</h2>
    <p>{{ pageName(place, name) }}</p>
    <FieldControl :key="field.id" placement="card" :option-document="documentName" :field="field" :document-name="name"
      :readonly="readonly || fields.waiting" :invalid="fields.status[field.id] === 'invalid'"
      :model-value="fields.values[field.id]" @update:model-value="fields.set(field.id, $event)"
      @incomplete="fields.set(field.id, null, true)" @save="fields.save(field.id)" @adopt="emit('adopt', $event)" />
    <div class="buttons">
      <button v-if="fields.fields[0].id !== field.id" type="button" :disabled="busy"
        @click="emit('back')">{{ t("mode.back") }}</button>
      <button type="button" :disabled="busy" @click="emit('show')">{{ t("mode.show") }}</button>
    </div>
  </section>
</template>

<style scoped>
.card :deep(:is(input, textarea, select, button, output)) {
  min-width: 0;
  max-width: 100%;
  scroll-margin-bottom: 30vh;
}
.card :deep(input[type=radio]) { flex-shrink: 0; }
.buttons { margin-block: 1rem; gap: 0.5rem; }
</style>
