<script setup lang="ts">
import { computed } from "vue";
import { signatureImage, type Field, type Place, type Value } from "../api.ts";
import { t } from "../strings.ts";
import { fixed, label, pageName, toISO } from "./order.ts";

const props = defineProps<{
  field: Field;
  modelValue: Value | null;
  placement: "page" | "card";
  place?: Place;
  documentName?: string;
  readonly?: boolean;
  invalid?: boolean;
}>();
const emit = defineEmits<{
  "update:modelValue": [value: Value | null];
  save: [];
  adopt: [field: Field];
}>();

const kind = computed(() => props.field.kind);
const locked = computed(() => props.readonly || fixed(props.field));
const name = computed(() => t("pages.name", {
  label: label(props.field),
  page: pageName(props.place ?? props.field.places[0], props.documentName),
}));
const attributes = computed(() => ({
  "aria-label": name.value,
  "aria-invalid": props.invalid || undefined,
  required: props.field.required && !locked.value,
}));
const auto: Record<string, string> = {
  fullName: "name", firstName: "given-name", lastName: "family-name",
  email: "email", emailAddress: "email", company: "organization", title: "organization-title",
};
const type = computed(() => auto[kind.value] === "email" ? "email" : kind.value === "date" ? "date" : "text");
const mode = computed(() => ["number", "numerical"].includes(kind.value) ? "decimal"
  : type.value === "date" ? "numeric" : type.value === "email" ? "email" : "text");

function update(value: Value | null) {
  if (!locked.value) emit("update:modelValue", value);
}

function input(event: Event) {
  const { value } = event.target as HTMLInputElement;
  update(type.value === "date" ? value.replace(/^(\d{4})-(\d\d)-(\d\d)$/, "$2/$3/$1") || null : value || null);
}
</script>

<template>
  <output v-if="kind === 'note' || kind === 'dateSigned'" :aria-label="name" tabindex="0" dir="auto">{{
    modelValue || (kind === 'dateSigned' ? t("pages.date") : "")
  }}</output>
  <button v-else-if="kind === 'signHere' || kind === 'initialHere'" type="button"
    :aria-label="name" :disabled="locked" @click="emit('adopt', field)">
    <img v-if="modelValue && typeof modelValue === 'object'" :src="signatureImage(modelValue.adopted)" :alt="name" />
    <template v-else>{{ t(kind === 'signHere' ? 'field.signHere' : 'field.initialHere') }}</template>
  </button>
  <input v-else-if="kind === 'checkbox'" v-bind="attributes" type="checkbox" :disabled="locked"
    :checked="modelValue === true" @change="update(($event.target as HTMLInputElement).checked)" @blur="emit('save')" />
  <template v-else-if="kind === 'radioGroup'">
    <label v-for="(radio, index) in place ? [place] : field.places" :key="index">
      <input v-bind="attributes" type="radio" :name="field.id" :disabled="locked"
        :aria-label="t('pages.option', { name, option: radio.option ?? '' })"
        :value="radio.option" :checked="modelValue === radio.option"
        @change="update(radio.option ?? null)" @blur="emit('save')" />
      <template v-if="placement === 'card'">{{ radio.option }}</template>
    </label>
  </template>
  <select v-else-if="kind === 'list'" v-bind="attributes" autocomplete="off" :disabled="locked"
    :value="modelValue ?? ''" @change="update(($event.target as HTMLSelectElement).value || null)" @blur="emit('save')">
    <option value="">{{ t("pages.choose") }}</option>
    <option v-for="(option, index) in field.options" :key="index" :value="option">{{ option }}</option>
  </select>
  <input v-else v-bind="attributes" :type="type" :inputmode="mode" :autocomplete="auto[kind] ?? 'off'"
    :readonly="locked" :value="type === 'date' ? toISO(String(modelValue ?? '')) : modelValue ?? ''"
    @input="input" @blur="emit('save')" />
</template>

<style scoped>
output, select {
  display: block;
  background: var(--background);
  color: var(--text);
  font: inherit;
  max-width: 100%;
  min-height: 24px;
}
label {
  display: flex;
  gap: 0.5rem;
  align-items: center;
  margin: 0;
}
input:is([type=checkbox], [type=radio]) {
  width: 24px;
  height: 24px;
  min-height: 24px;
  margin: 0;
  padding: 0;
}
img {
  background: white;
  max-width: 100%;
  max-height: 100%;
}
</style>
