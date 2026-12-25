<script setup lang="ts">
import { computed } from "vue";
import { signatureImage, type Field, type Place, type Value } from "../api.ts";
import { t } from "../strings.ts";
import { choices, fixed, label, pageName, toISO, valid } from "./order.ts";

const props = defineProps<{
  field: Field;
  modelValue: Value | null;
  placement: "page" | "card";
  place?: Place;
  focused?: boolean;
  markWidth?: number;
  markHeight?: number;
  documentName?: string;
  optionDocument?: (id: number) => string | undefined;
  readonly?: boolean;
  invalid?: boolean;
}>();
const emit = defineEmits<{
  "update:modelValue": [value: Value | null];
  incomplete: [];
  save: [];
  adopt: [field: Field];
}>();

const kind = computed(() => props.field.kind);
const locked = computed(() => props.readonly || fixed(props.field));
const fieldName = (place: Place) => t("pages.name", {
  label: label(props.field),
  page: pageName(place, props.optionDocument?.(place.document) ?? props.documentName),
});
const name = computed(() => fieldName(props.place ?? props.field.places[0]));
const multiline = typeof props.modelValue === "string" && /[\r\n]/.test(props.modelValue);
const options = computed(() => choices(props.field));
const selection = computed(() => options.value.findIndex(option => option.value === props.modelValue));
const asOutput = computed(() => kind.value === "note" || kind.value === "dateSigned" ||
  (locked.value && (kind.value === "list" || !valid(props.field, props.modelValue))));
const display = computed(() => options.value[selection.value]?.text ?? props.modelValue);
const preview = computed(() => {
  const text = display.value;
  if (typeof text !== "string" || !text || (kind.value === "radioGroup" && !asOutput.value)) return false;
  // Allow a full em per character and room for native picker buttons.
  const picker = kind.value === "list" || kind.value === "date";
  return multiline || (props.markHeight ?? 48) < 20 ||
    [...text].length * 18 + (picker ? 48 : 0) > (props.markWidth ?? 240);
});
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

function choose(value: Value | null) {
  update(value);
  emit("save");
}

function blur(event: FocusEvent) {
  if (type.value === "date" && !locked.value) {
    // Browsers can leave the value empty through several edits without firing input.
    const date = event.target as HTMLInputElement;
    if (date.validity.badInput) {
      emit("incomplete");
      return;
    }
    if (!date.value && props.modelValue === null && props.invalid) update(null);
  }
  emit("save");
}

function input(event: Event) {
  const { value, validity } = event.target as HTMLInputElement;
  if (type.value === "date" && validity.badInput) {
    emit("incomplete");
    return;
  }
  update(type.value === "date" ? value.replace(/^(\d{4})-(\d\d)-(\d\d)$/, "$2/$3/$1") || null : value || null);
}
</script>

<template>
  <output v-if="asOutput" :aria-label="name" tabindex="0" dir="auto">{{
    display || (kind === 'dateSigned' ? t("pages.date") : "")
  }}</output>
  <button v-else-if="kind === 'signHere' || kind === 'initialHere'" type="button"
    :aria-label="t(kind === 'signHere' ? 'field.signHere' : 'field.initialHere') + ' ' + name + t(modelValue ? 'ink.signed' : 'ink.empty')" :disabled="locked" @click="emit('adopt', field)">
    <img v-if="modelValue && typeof modelValue === 'object'" :src="signatureImage(modelValue.adopted)" :alt="name" />
    <template v-else>{{ t(kind === 'signHere' ? 'field.signHere' : 'field.initialHere') }}</template>
  </button>
  <input v-else-if="kind === 'checkbox'" v-bind="attributes" type="checkbox" :disabled="locked"
    :checked="modelValue === true" @change="choose(($event.target as HTMLInputElement).checked)" @blur="emit('save')" />
  <template v-else-if="kind === 'radioGroup'">
    <component :is="placement === 'card' ? 'label' : 'span'" v-for="(radio, index) in place ? [place] : field.places" :key="index">
      <input v-bind="attributes" type="radio" :name="field.id" :disabled="locked"
        :aria-label="t('pages.option', { name: fieldName(radio), option: radio.option ?? '' })"
        :value="radio.option" :checked="modelValue === radio.option"
        @change="choose(radio.option ?? null)" @blur="emit('save')" />
      <template v-if="placement === 'card'">{{ radio.option }}</template>
    </component>
  </template>
  <select v-else-if="kind === 'list'" v-bind="attributes" autocomplete="off" :disabled="locked"
    :value="String(selection)" @blur="emit('save')"
    @change="choose(options[($event.target as HTMLSelectElement).selectedIndex - 1]?.value ?? null)">
    <option value="-1">{{ t("pages.choose") }}</option>
    <option v-for="(option, index) in options" :key="index" :value="String(index)">{{ option.text }}</option>
  </select>
  <textarea v-else-if="multiline && type !== 'date'" v-bind="attributes" :readonly="locked"
    :value="String(modelValue ?? '')" @input="input" @blur="blur" />
  <input v-else v-bind="attributes" :type="type" :inputmode="mode" :autocomplete="auto[kind] ?? 'off'"
    :readonly="locked" :value="type === 'date' ? toISO(String(modelValue ?? '')) : modelValue ?? ''"
    @input="input" @blur="blur" />
  <template v-if="preview">
    <b v-if="placement === 'page'" class="more" aria-hidden="true">…</b>
    <bdi v-if="!asOutput && (placement === 'card' || focused)" class="full" aria-hidden="true">{{ display }}</bdi>
  </template>
</template>

<style scoped>
.full {
  display: block;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  background: var(--background);
}
output {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
input[type=radio][aria-invalid=true] {
  outline: 2px solid var(--danger);
}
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
