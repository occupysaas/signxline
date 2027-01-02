<script setup lang="ts">
import { words as section } from "./i18n";
import { allowed } from "./rights";
import { computed, nextTick, ref } from "vue";
import { affected, LostSession, prepare, type DocumentInfo, type Edit } from "./api";
import { attach, detach, enqueue, flush, ready, send, track, type Work } from "./queue";
import { reveal, visible } from "./switch";

const words = section("documents");

const props = defineProps<{ work: Work }>();
const emit = defineEmits<{ lost: [] }>();

const documents = computed(() => props.work.base?.documents ?? []);
const canUpload = computed(() => allowed(props.work.base?.rights ?? [], "files"));
const locked = computed(() => !ready(props.work));
const review = ref<{ file: DocumentInfo; action: "remove" | "replace"; ids: string[]; kept: boolean }>();
const panel = ref<HTMLElement>();
const list = ref<HTMLElement>();
const starting = ref(false);
const unprepared = ref(false);
const retryable = computed(() => documents.value.some(d => d.remedy === "retry"));

function guard(work: Promise<unknown>) {
  return work.catch(error => {
    if (error instanceof LostSession) emit("lost");
    else throw error;
  });
}
function save(edit: Edit) {
  enqueue(props.work.id, [edit]);
  return guard(flush(props.work.id));
}
async function move(index: number, by: number) {
  const ids = documents.value.map(d => d.id);
  const [id] = ids.splice(index, 1);
  ids.splice(index + by, 0, id);
  await save({ op: "orderFiles", ids });
}
async function ask(file: DocumentInfo, action: "remove" | "replace") {
  const rows = props.work.base?.dependencies ?? [];
  review.value = { file, action, ids: affected(file.id, rows),
    kept: rows.some(row => row.parent === file.id && row.protected) };
  await nextTick();
  reveal(panel.value);
}
async function close() {
  review.value = undefined;
  await nextTick();
  reveal(list.value);
}
async function remove() {
  const { file, ids } = review.value!;
  await close();
  await save({ op: "removeFile", id: file.id, deleteIds: ids });
}
async function choose(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  const old = review.value;
  if (!file) return;
  input.value = "";
  if (old) await close();
  await guard(attach(props.work.id, file, old && { id: old.file.id, revision: old.file.source ?? old.file.revision, deleteIds: old.ids }));
}
async function again() {
  starting.value = true;
  unprepared.value = false;
  try {
    track(await prepare(props.work));
  } catch (error) {
    if (error instanceof LostSession) emit("lost");
    else unprepared.value = true;
  } finally {
    starting.value = false;
  }
}
</script>

<template>
  <section>
    <h3 ref="list" tabindex="-1">{{ words.title }}</h3>
    <p v-if="!documents.length">{{ words.none }}</p>
    <ol>
      <li v-for="(file, index) in documents" :id="`file-${file.id}`" :key="file.id" tabindex="-1">
        <p>
          <bdi>{{ visible(file.name) }}</bdi> · {{ words.states[file.state] }}
          <span v-if="file.error">{{ file.error === "ACCOUNT_LACKS_PERMISSIONS" ? words.disabledField : visible(file.error) }}</span>
          {{ file.remedy && file.state === "failed" ? words.remedies[file.remedy] : "" }}
        </p>
        <button type="button" :disabled="locked || !index" @click="move(index, -1)">{{ words.up({ name: visible(file.name) }) }}</button>
        <button type="button" :disabled="locked || index === documents.length - 1" @click="move(index, 1)">{{ words.down({ name: visible(file.name) }) }}</button>
        <button v-if="canUpload && (allowed(work.base?.rights ?? [], 'delete') || !work.base?.dependencies.some(row => row.parent === file.id))" type="button" :disabled="locked" @click="ask(file, 'replace')">{{ words.replace({ name: visible(file.name) }) }}</button>
        <button v-if="allowed(work.base?.rights ?? [], 'delete') || !work.base?.dependencies.some(row => row.parent === file.id)" type="button" :disabled="locked" @click="ask(file, 'remove')">{{ words.remove({ name: visible(file.name) }) }}</button>
      </li>
    </ol>
    <div v-if="review" ref="panel" role="group" tabindex="-1" aria-labelledby="review">
      <p id="review">{{ review.kept ? words.kept
        : review.action === "remove" ? words.removing({ name: visible(review.file.name) }) : words.replacing({ name: visible(review.file.name) }) }}</p>
      <p v-if="!review.kept">{{ review.ids.length ? words.fields(review.ids.length) : words.nothing }}</p>
      <ul><li v-for="id in review.ids" :key="id">{{ id }}</li></ul>
      <template v-if="!review.kept">
        <button v-if="review.action === 'remove'" type="button" :disabled="locked" @click="remove">{{ words.confirm }}</button>
        <label v-else-if="canUpload">{{ words.choose }} <input type="file" name="replacement" :disabled="locked" @change="choose" /></label>
      </template>
      <button type="button" @click="close">{{ words.cancel }}</button>
    </div>
    <button v-if="retryable" type="button" :disabled="starting" @click="again">{{ words.again }}</button>
    <p v-if="unprepared" role="alert">{{ words.unprepared }}</p>
    <p v-if="work.fileChanged" role="alert">{{ words.changed }}</p>
    <p v-if="work.upload" :role="work.upload.failed ? 'alert' : 'status'">
      {{ work.upload.failed ? words.failed : words.sending }} <bdi>{{ visible(work.upload.file.name) }}</bdi>
    </p>
    <template v-if="work.upload?.failed">
      <button v-if="canUpload" type="button" @click="guard(send(work.id))">{{ words.retry }}</button>
      <button type="button" @click="detach(work.id)">{{ words.drop }}</button>
    </template>
    <label v-if="!review && canUpload">{{ words.add }} <input type="file" name="addition" :disabled="locked" @change="choose" /></label>
  </section>
</template>
