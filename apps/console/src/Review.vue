<script setup lang="ts">
import { words as section } from "./i18n";
import { allowed } from "./rights";
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { act } from "./actions";
import { LostSession, Refused, review, type Proposal, type Delivery, type MailInfo, type Problem, type Review, type Snapshot } from "./api";
import { label, localInstant } from "./display";
import { changed, flush, work as current, type Work } from "./queue";
import { common, phoneCheck, effect, kinds, labels, place } from "./format";
import { reveal, visible } from "./switch";
import Banner from "./Banner.vue";
import { shown } from "./visit";

const words = section("review");

const props = defineProps<{ work: Work; proposal?: Proposal }>();
const proposed = computed<Proposal>(() => props.proposal ?? { action: "send" });
const button = computed(() => {
  const p = proposed.value;
  if (p.action === "move" || p.action === "restore") return common[p.action];
  if (p.action === "correct") return p.resend ? words.bothActions : words.apply;
  return p.action === "void" ? words.void : words.resend;
});
const emit = defineEmits<{ unavailable: []; lost: []; stale: []; close: []; show: [problem: Problem]; sent: [snapshot: Snapshot] }>();

type Phase = "done" | keyof typeof words.phases;
const phases = computed(() => props.proposal ? { ...words.phases, ...words.action } : words.phases);
const phase = ref<Phase>("saving");
const made = ref<Review>();
const differs = ref(false);
const seen = ref<string[]>([]);
const alarming = computed(() => ["failed", "busy", "unsaved", "changed", "unknown", "expired"].includes(phase.value));
const heading = ref<HTMLElement>();
const errors = ref<HTMLElement>();
const root = ref<HTMLElement>();
const base = computed(() => props.work.base);
const permitted = computed(() => {
  const rights = base.value?.rights ?? [];
  const action = props.proposal?.action ?? "send";
  return allowed(rights, action) || (action === "move" && allowed(rights, "discard"));
});
const preparing = computed(() => !!base.value?.documents.some(d => d.state === "waiting" && !d.remedy));

let active = true;
let runs = 0;
async function run() {
  const mine = ++runs;
  const stopped = () => !active || mine !== runs;
  made.value = undefined;
  seen.value = [];
  if (props.work.action) return void (phase.value = "unknown");
  phase.value = "saving";
  try {
    await flush(props.work.id);
    if (stopped()) return;
    const now = current(props.work.id);
    if (!now || (!props.proposal && changed(now))) return void (phase.value = "unsaved");
    if (!props.proposal && preparing.value) return void (phase.value = "preparing");
    phase.value = "asking";
    const revision = now.revision;
    const answer = await review({ id: now.id, revision, proposal: proposed.value });
    if (stopped()) return;
    if (current(now.id)?.revision !== revision) return void (phase.value = "changed");
    made.value = answer;
    phase.value = "done";
    if (answer.errors.length) {
      await nextTick();
      // Whoever went on elsewhere hears of it, but keeps typing there.
      const now = document.activeElement;
      if (!now || now === document.body || root.value?.contains(now)) reveal(errors.value);
    }
  } catch (error) {
    if (stopped()) return;
    if (error instanceof LostSession) return emit("lost");
    phase.value = "failed";
    if (!(error instanceof Refused)) return;
    if (error.code === "ENVELOPE_DOES_NOT_EXIST") return emit("unavailable");
    if (error.status === 503) phase.value = "busy";
    else if (error.final) {
      phase.value = "changed";
      emit("stale");
    }
  }
}
async function confirm(again = false) {
  const { work: item } = props;
  const token = made.value?.token;
  if (phase.value === "sending" || (!again && !token)) return;
  runs++;
  phase.value = "sending";
  const proposal = proposed.value;
  try {
    const outcome = await act(item, again ? undefined
      : { id: item.id, revision: item.revision, action: proposal.action, confirmation: { proposal, token: token!, acknowledged: seen.value } });
    if (!active) return;
    if (typeof outcome === "object") return emit("sent", outcome);
    made.value = undefined;
    phase.value = outcome;
  } catch (error) {
    if (!active) return;
    if (error instanceof LostSession) return emit("lost");
    if (error instanceof Refused && error.code === "ENVELOPE_DOES_NOT_EXIST") return emit("unavailable");
    // It was refused for good. A new review says why, or shows what is different.
    differs.value = true;
    if (error instanceof Refused && error.code !== "REVIEW_CHANGED") {
      emit("stale");
      made.value = undefined;
      phase.value = "changed";
    }
    if (!props.proposal || phase.value !== "changed") await run();
  }
  await nextTick();
  reveal(heading.value);
}
watch(preparing, now => { if (!now && phase.value === "preparing") void run(); });
// What somebody else saved isn't what was reviewed.
watch(() => props.work.revision, () => {
  if (phase.value !== "done") return;
  made.value = undefined;
  phase.value = "changed";
});
onMounted(() => { reveal(heading.value); void run(); });
onUnmounted(() => { active = false; });

const person = (id: string) => base.value?.people.find(p => p.id === id);
const called = (id: string) => visible(person(id)?.name || person(id)?.role || id);
const fieldsOf = (id: string) => base.value?.fields.filter(f => f.ownerId === id) ?? [];
function field(id: string) {
  const found = base.value?.fields.find(f => f.id === id);
  return found ? `${label(kinds, found.type)} · ${called(found.ownerId)} · ${place.page(found.page)}` : visible(id);
}
function about({ target, path }: Problem) {
  if (target === "envelope" && path) return visible(path);
  if (target === "file") return visible(base.value?.documents.find(d => d.id === path)?.name ?? path);
  if (target === "person") return called(path);
  if (target === "field") return field(path);
  if (target === "text") return `“${visible(base.value?.missing.find(m => m.id === path)?.query ?? path)}”`;
  return "";
}
function said(problem: Problem) {
  const { target, message } = problem;
  const known: Record<string, string | ((values: { name: string }) => string)> = words[target];
  const name = about(problem);
  if (!name && target === "field" && message === "clipped") return words.field.clippedUnnamed;
  if (!name && target === "envelope" && message === "requiredCustomField") return words.envelope.requiredCustomFieldUnnamed;
  const entry = Object.hasOwn(known, message) ? known[message] : undefined;
  if (typeof entry === "function") return entry({ name });
  if (entry) return name ? words.namedDetail({ name, detail: entry }) : entry;
  const code = visible(message);
  return name ? words.other({ name, code }) : words.otherUnnamed({ code });
}
const plan = computed(() => made.value?.deadlines.find(d => d.kind === "send"));
const pause = computed(() => !!base.value?.workflow.pauses.some(p => p.order === undefined));
/** The server's warnings are `kind:id`. */
const warnings = computed(() => (made.value?.warnings ?? []).map(key => {
  const [kind, id] = key.split(":");
  const problem: Problem = { target: "field", path: id, message: kind };
  const name = about(problem);
  const text = kind === "overlap" ? words.overlap({ name }) : words.namedDetail({ name, detail: visible(kind) });
  return { key, text, problem };
}));
/** Messages to a phone don't have the sender's words. */
const mailed = (one: Delivery) => ![one.method, person(one.id)?.delivery].some(way => way === "text" || way === "whatsapp");
const groups = computed(() => {
  const all = new Map<number, Delivery[]>();
  for (const one of made.value?.delivery ?? []) all.set(one.order, [...all.get(one.order) ?? [], one]);
  return [...all];
});
const mails = computed(() => (["now", "soon", "later", "end", "maybe"] as const).map(when =>
  ({ when, rows: made.value?.mail.filter(m => m.when === when) ?? [] as MailInfo[] }))
  .filter(({ when, rows }) => rows.length || (props.proposal ? when === "now" : when !== "maybe" && when !== "soon")));
</script>

<template>
  <section ref="root">
    <h3 ref="heading" tabindex="-1">{{ proposal ? button : words.title }}</h3>
    <p v-if="!proposal && base && allowed(base.rights, 'messages')">{{ words.brand({ name: base.brand ? visible(base.brand.name) : words.noneSignxline }) }}</p>
    <Banner v-if="shown" :visit="shown" />
    <p v-if="!proposal">{{ words.nothing }}</p>
    <button type="button" :disabled="phase === 'sending' || phase === 'unknown'" @click="emit('close')">{{ proposal && proposal.action !== "correct" && proposal.action !== "void" ? words.cancel : words.back }}</button>
    <p v-if="differs && phase === 'done'" role="alert">{{ proposal ? words.revised : words.differs }}</p>
    <p :role="alarming ? 'alert' : 'status'">
      {{ phase === "done" ? "" : phases[phase] }}
      <template v-if="!proposal && made?.token && phase === 'done'">{{ words.ready }}</template>
    </p>
    <button v-if="phase === 'unknown'" type="button" @click="confirm(true)">{{ words.retry }}</button>
    <button v-else-if="alarming" type="button" @click="run">{{ words.again }}</button>
    <template v-if="made && base">
      <section v-if="made.errors.length" ref="errors" tabindex="-1" role="alert">
        <h4>{{ words.errors }}</h4>
        <ul>
          <li v-for="(problem, i) in made.errors" :key="i">
            <bdi>{{ said(problem) }}</bdi>
            <button v-if="problem.target !== 'envelope'" type="button" :aria-label="words.showItem({ name: about(problem) })" @click="emit('show', problem)">{{ words.show }}</button>
          </li>
        </ul>
      </section>
      <template v-else>
        <section v-if="warnings.length">
          <h4>{{ words.warnings }}</h4>
          <ul>
            <li v-for="warning in warnings" :key="warning.key">
              <bdi>{{ warning.text }}</bdi>
              <button type="button" :aria-label="words.showItem({ name: about(warning.problem) })" @click="emit('show', warning.problem)">{{ words.show }}</button>
              <label><input v-model="seen" type="checkbox" :value="warning.key" /> {{ words.seen }}</label>
            </li>
          </ul>
        </section>
        <template v-if="!proposal">
        <h4>{{ words.files }}</h4>
        <ol><li v-for="file in base.documents" :key="file.id"><bdi>{{ visible(file.name) }}</bdi> · {{ words.pages(file.pages) }}</li></ol>
        <h4>{{ words.turns }}</h4>
        <section v-for="[order, people] in groups" :key="order">
          <h5>{{ words.turn({ n: order }) }}</h5>
          <ul>
            <li v-for="one in people" :key="one.id">
              <p>
                <strong><bdi>{{ called(one.id) }}</bdi></strong>
                <template v-if="person(one.id)"> · {{ words.kinds[person(one.id)!.kind] }}</template>
                <template v-if="person(one.id)?.role"> · <bdi>{{ visible(person(one.id)!.role!) }}</bdi></template>
              </p>
              <p>{{ label(words.methods, one.method) }} <bdi>{{ person(one.id)?.number }}</bdi> <bdi>{{ phoneCheck(person(one.id)) }}</bdi> <template v-if="person(one.id)?.hasCode">{{ words.code }}</template>
                <template v-if="one.method !== 'decided'">{{ one.completionCopy ? words.copied : words.uncopied }}</template></p>
              <dl v-if="mailed(one)">
                <dt>{{ words.subject }}</dt><dd><bdi>{{ visible(one.subject) }}</bdi></dd>
                <template v-if="one.body"><dt>{{ words.body }}</dt><dd class="body"><bdi>{{ one.body }}</bdi></dd></template>
              </dl>
              <details v-if="fieldsOf(one.id).length">
                <summary>{{ words.held(fieldsOf(one.id).length) }}</summary>
                <ul><li v-for="f in fieldsOf(one.id)" :key="f.id">{{ label(kinds, f.type) }} · {{ place.page(f.page) }}</li></ul>
              </details>
              <p v-else-if="person(one.id)?.eligible">{{ words.noFields }}</p>
            </li>
          </ul>
        </section>
        </template>
        <h4>{{ words.mails }}</h4>
        <template v-for="{ when, rows } in mails" :key="when">
          <h5>{{ proposal && when === 'now' ? words.now : words.when[when] }}</h5>
          <p v-if="!rows.length">{{ words.nobody }}</p>
          <ul v-else>
            <li v-for="(row, i) in rows" :key="i">
              {{ label(row.channel === "whatsapp" ? words.whatsappMail : row.channel === "text" ? words.textMail : words.emailMail, row.kind) }}: <bdi>{{ row.name ? visible(row.name) : words.someone }}</bdi> <span v-if="row.members !== undefined">({{ words.members(row.members) }})</span> <bdi v-if="row.email">{{ visible(row.email) }}</bdi>
            </li>
          </ul>
        </template>
        <template v-if="!proposal || proposal.action === 'move' && made.deadlines.length">
        <h4>{{ words.deadlines }}</h4>
        <p v-for="(due, i) in made.deadlines" :key="i">{{ label(words.due, due.kind) }}<template v-if="due.person"> · <bdi>{{ visible(due.person) }}</bdi></template>: <time :datetime="due.at">{{ localInstant(due.at) }}</time></p>
        </template>
        <template v-if="!proposal">
        <p v-if="made.deadlines.some(d => d.kind === 'expire')">{{ words.counted }}</p>
        <p>{{ labels.notices }}: {{ effect(made.notice ?? base.notice, made.notice ?? base.defaults).join(" ") }}</p>
        <p v-if="plan">{{ words.planned({ at: localInstant(plan.at) }) }} <template v-if="pause">{{ words.both }}</template></p>
        <p v-else-if="pause">{{ words.paused }}</p>
        </template>
        <button v-if="permitted" type="button" :disabled="!made.token || (proposal?.action === 'resend' && !made.mail.length) || phase !== 'done' || seen.length < warnings.length"
          :aria-describedby="seen.length < warnings.length ? 'unseen' : undefined" @click="confirm()">{{ proposal ? button : plan ? words.plan : words.confirm }}</button>
        <span v-if="seen.length < warnings.length" id="unseen"> {{ words.unseen }}</span>
      </template>
    </template>
  </section>
</template>

<style scoped>
.body { white-space: pre-wrap; }
dd { overflow-wrap: anywhere; }
button { min-height: 2.75rem; }
label { display: block; }
</style>
