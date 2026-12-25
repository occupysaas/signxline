<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, type ObjectDirective } from "vue";

import { ApiError, finish, pageImage, type Content, type Field, type Value } from "../api.ts";
import FieldControl from "../fields/FieldControl.vue";
import { imageWidth, layout, sheets } from "../fields/layout.ts";
import { label, pageName } from "../fields/order.ts";
import { useFields } from "../fields/store.ts";
import ActionBar from "../parts/ActionBar.vue";
import { useSession } from "../session.ts";
import { problemText, t } from "../strings.ts";
import PageText from "./PageText.vue";

const props = defineProps<{ content: Content }>();
const emit = defineEmits<{ reload: []; adopt: [field: Field] }>();
const { state, draft, busy, run, leave } = useSession();
const readonly = state.value.step === "read_only";
const fields = useFields(props.content, readonly ? new Map() : draft);
const current = ref<string>();
const root = ref<HTMLElement>();
const width = ref(0);
const ratio = ref(window.devicePixelRatio || 1);
const first = ref(0);
const pages = sheets(props.content);
const arranged = computed(() => pages.map(page => layout(page, width.value)));
const pixels = computed(() => imageWidth(width.value, ratio.value));
const blocked = computed(() => busy.value || fields.waiting);

function measure() {
  width.value = root.value?.clientWidth || window.innerWidth;
  ratio.value = window.devicePixelRatio || 1;
}

let observer: IntersectionObserver;
let size: ResizeObserver;
onMounted(() => {
  measure();
  size = new ResizeObserver(measure);
  size.observe(root.value!);
  window.addEventListener("resize", measure);
  const visible = new Set<number>();
  observer = new IntersectionObserver(entries => {
    for (const entry of entries) {
      const index = Number((entry.target as HTMLElement).dataset.page);
      if (entry.isIntersecting) visible.add(index);
      else visible.delete(index);
    }
    if (visible.size) first.value = Math.min(...visible);
  });
  root.value!.querySelectorAll("[data-page]").forEach(el => observer.observe(el));
});
onBeforeUnmount(() => {
  size.disconnect();
  images.clear();
  observer.disconnect();
  window.removeEventListener("resize", measure);
});

// Reattach the same image on the way back. The response is no-store.
const images = new Map<number, HTMLImageElement>();
const failed = ref(new Set<number>());
function attach(el: HTMLElement, index: number) {
  const page = pages[index];
  const url = pageImage(page.document, page.page, pixels.value);
  let image = images.get(index);
  if (image?.getAttribute("src") !== url) {
    image = new Image();
    images.set(index, image);
    image.alt = "";
    image.fetchPriority = index === first.value ? "high" : "low";
    image.onerror = () => {
      if (images.get(index) === image) failed.value.add(index);
    };
    image.src = url;
  }
  el.replaceChildren(image);
}
const vImage: ObjectDirective<HTMLElement, number> = {
  mounted: (el, binding) => attach(el, binding.value),
};

function retry(index: number) {
  images.delete(index);
  failed.value.delete(index);
}

async function focus(field: Field) {
  current.value = field.id;
  const { document, page } = field.places[0];
  first.value = pages.findIndex(p => p.document === document && p.page === page);
  await nextTick();
  const target = [...root.value!.querySelectorAll<HTMLElement>("[data-field]")]
    .find(el => el.dataset.field === field.id);
  target?.querySelector<HTMLElement>("input, select, button, output")?.focus({ preventScroll: true });
  target?.scrollIntoView({ block: "center" });
}

function adopt(field: Field) {
  fields.warning = t("pages.adopt");
  emit("adopt", field);
}

async function complete() {
  await fields.proceed(async () => {
    const values: Record<string, Value> = {};
    for (const [id, value] of Object.entries(fields.values)) {
      if (value !== null) values[id] = value;
    }
    try {
      await run(() => finish(props.content.revision, values));
    } catch (e) {
      if (e instanceof ApiError && e.code === "conflict") {
        emit("reload");
        return;
      }
      if (e instanceof ApiError && e.fields?.length) {
        const missing = fields.fields.filter(f => e.fields!.includes(f.id));
        if (missing.length) {
          fields.warning = t("pages.invalid", { fields: missing.map(label).join(", ") });
          await focus(missing[0]);
          return;
        }
      }
      fields.warning = problemText(e);
    }
  });
}

defineExpose({ proceed: fields.proceed, fields, current, focus });
</script>

<template>
  <div ref="root">
    <section v-for="(page, i) in arranged" :key="i" :data-page="i">
      <h2>{{ pageName(page, page.name) }}</h2>
      <PageText :document="page.document" :page="page.page" :has-text="page.hasText" />
      <div v-if="failed.has(i)">
        <p class="error">{{ t("pages.image") }}</p>
        <button type="button" @click="retry(i)">{{ t("retry") }}</button>
      </div>
      <div class="sheet" :style="{ height: page.bottom + 'px' }">
        <div v-if="!failed.has(i) && width && Math.abs(i - first) <= 3" :key="pixels" v-image="i"
          class="picture" :style="{ height: page.height + 'px' }"></div>
        <div v-for="({ field, place, style }, index) in page.targets" :key="index"
          class="target" :style="style" :data-field="field.id" @focusin="current = field.id">
          <FieldControl placement="page" :field="field" :place="place" :document-name="page.name"
            :readonly="readonly || fields.waiting" :invalid="fields.status[field.id] === 'invalid'"
            :model-value="fields.values[field.id]" @update:model-value="fields.set(field.id, $event)"
            @save="fields.save(field.id)" @adopt="adopt" />
        </div>
      </div>
    </section>
    <p v-if="readonly && fields.warning" role="alert" class="error">{{ fields.warning }}</p>
    <ActionBar :fields="fields" :current="current" :busy="blocked" :readonly="readonly"
      @next="focus(fields.next(current)!)" @finish="complete"
      @close="leave().catch(e => fields.warning = problemText(e))" />
  </div>
</template>

<style scoped>
.sheet {
  position: relative;
  outline: 1px solid var(--border);
}
.picture :deep(img) {
  width: 100%;
  height: 100%;
  display: block;
}
.target {
  position: absolute;
  scroll-margin-block: 25vh;
}
.target :deep(:is(input, label, button, output, select)) {
  width: 100%;
  min-width: 0;
  min-height: 24px;
  height: 100%;
  padding: 0;
  margin: 0;
  overflow: auto;
  font-size: 1rem;
}
.target :deep(input:is([type=checkbox], [type=radio])) {
  appearance: none;
  position: relative;
  border: none;
  background: transparent;
  cursor: pointer;
}
.target :deep(input:is([type=checkbox], [type=radio])::before) {
  content: "";
  display: block;
  position: absolute;
  left: clamp(0px, var(--cx) - var(--mark) / 2, 100% - var(--mark));
  top: clamp(0px, var(--cy) - var(--mark) / 2, 100% - var(--mark));
  width: var(--mark);
  height: var(--mark);
  border: 1px solid var(--accent);
  background: var(--background);
}
.target :deep(input[type=radio]::before) {
  border-radius: 50%;
}
.target :deep(input:checked::before) {
  background: var(--accent);
}
.target:focus-within {
  z-index: 2;
}
.target :deep(:is(input:not([type=checkbox], [type=radio]), select, output, button):focus) {
  --expanded: min(var(--column), max(100%, 15rem));
  position: relative;
  width: var(--expanded);
  left: min(0px, var(--room) - var(--expanded));
  min-height: max(100%, 3rem);
  font-size: 1.125rem;
  outline: 3px solid var(--accent);
}
.target :deep(output:focus) {
  height: auto;
  white-space: pre-wrap;
}
section :deep(button) {
  scroll-margin-bottom: 30vh;
}
</style>
