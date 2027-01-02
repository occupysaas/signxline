<script setup lang="ts">
import { words as section } from "./i18n";
import { computed } from "vue";
import type { Clock, Snapshot } from "./api";
import { label, localInstant } from "./display";
import { effect, labels } from "./format";
import { visible } from "./switch";

const words = section("workflow");

const props = defineProps<{ snapshot: Snapshot; editing: boolean }>();

const info = computed(() => props.snapshot.workflow);
const locks = computed(() => props.snapshot.locks.map(lock => label(words.locks, lock.reason)));
const ruled = computed(() => {
  const { visits, access, pauses, schedule, branches } = info.value;
  return !!(visits.length || access || pauses.length || schedule || branches.length);
});
const name = (id: string) => visible(props.snapshot.people.find(p => p.id === id)?.name || id);
const seen = computed(() => props.snapshot.people.map(person => ({
  person, files: props.snapshot.documents.filter(d => info.value.access?.some(a => a.personId === person.id && a.documentId === d.id)),
})));
function duration(clock: Clock) {
  const delay = clock.delay ?? "";
  const [days, rest] = delay.includes(".") ? delay.split(".") : ["0", delay];
  return { days: Number(days), rest };
}
function schedule(clock: Clock) {
  if (clock.at) return localInstant(clock.at);
  const { days, rest } = duration(clock);
  return days ? words.scheduledDays(days, { rest }) : words.scheduled.delay({ span: rest });
}
function pauseText({ order, clock, decided }: Snapshot["workflow"]["pauses"][number]) {
  if (order === undefined) return words.start;
  if (!clock) return (decided ? words.decided : words.sender)({ order });
  const text = decided ? words.conditional : words.pause;
  if (clock.at) return text.until({ order, at: localInstant(clock.at) });
  const { days, rest } = duration(clock);
  return days ? text.days(days, { order, rest }) : text.delay({ order, span: rest });
}
</script>

<template>
  <p v-for="text in locks" :key="text" role="status">{{ text }}</p>
  <p v-if="info.bulk">{{ label(words.bulk, info.bulk) }}</p>
  <template v-if="!editing">
    <h3>{{ labels.notices }}</h3>
    <p>{{ effect(snapshot.notice, snapshot.notice).join(" ") }}</p>
  </template>
  <p v-for="(due, i) in info.due" :key="i">{{ label(words.due, due.kind) }}<template v-if="due.person"> · <bdi>{{ visible(due.person) }}</bdi></template>: <time :datetime="due.at">{{ localInstant(due.at) }}</time></p>
  <section v-if="ruled">
    <h3>{{ words.title }}</h3>
    <p>{{ words.fixed }}</p>
    <p v-for="(visit, i) in info.visits" :key="i"><bdi>{{ words.visit({ host: visible(visit.host), signer: visible(visit.signer) }) }}</bdi></p>
    <template v-if="info.schedule">
      <h4>{{ words.schedule }}</h4>
      <p>{{ schedule(info.schedule) }}</p>
    </template>
    <template v-if="info.pauses.length">
      <h4>{{ words.pauses }}</h4>
      <ul>
        <li v-for="pause in info.pauses" :key="pause.order ?? 0">
          {{ pauseText(pause) }}
        </li>
      </ul>
    </template>
    <template v-if="info.access">
      <h4>{{ words.access }}</h4>
      <dl v-for="{ person, files } in seen" :key="person.id">
        <dt><bdi>{{ name(person.id) }}</bdi></dt>
        <dd v-for="file in files" :key="file.id"><bdi>{{ visible(file.name) }}</bdi></dd>
        <dd v-if="!files.length">{{ words.none }}</dd>
      </dl>
    </template>
    <template v-if="info.branches.length">
      <h4>{{ words.branches }}</h4>
      <div v-for="(branch, i) in info.branches" :key="i">
        <p><bdi>{{ words.branch({ signer: visible(branch.signer), slot: name(branch.slot) }) }}</bdi></p>
        <ul>
          <li v-for="(when, j) in branch.when" :key="j">
            <bdi>{{ words.premise({ person: name(when.person), field: visible(when.field), operator: visible(when.operator), value: visible(when.value ?? "") }) }}</bdi>
          </li>
        </ul>
      </div>
    </template>
  </section>
</template>
