<script setup lang="ts">
import { words as section } from "./i18n";
import { ref } from "vue";
import { visible } from "./switch";
import { label } from "./display";
import { discard, editor, type Member, type Group, type Profile, type Save } from "./members";

const words = section("accountPeople");

const props = defineProps<{ rows: Member[]; groups: Group[]; profiles: Profile[]; save: Save;
  mail: boolean; filter: { search: string; status: string } }>();
defineEmits<{ search: [query: { search: string; status: string }] }>();
const query = ref({ ...props.filter });
const states = words.states;
const { draft, open } = editor<Member>();
const notice = () => props.mail ? words.invitationMailQueued :
  words.operatorInvitation;
function invite() {
  open({ id: "", name: "", email: "", status: "", profile: 0, groups: [], admin: false, self: false, invited: true, revision: "" });
}
function submit(m: Member) {
  const body = { profile: m.profile, groups: m.groups };
  if (!m.id) return props.save("members", "POST", notice, undefined, { ...body, name: m.name, email: m.email });
  const leave = m.self && m.admin && !props.profiles.find(p => p.id === m.profile)?.admin;
  if (leave && !confirm(words.surrenderAdmin)) return;
  props.save("members/" + m.id, "PATCH", () => words.memberSaved, m.revision, body, leave);
}
function act(m: Member, action: "close" | "reopen" | "resend") {
  if (!discard()) return;
  if (action === "close" && !confirm(m.self ? words.closeSelf : words.closeOther)) return;
  props.save("members/" + m.id + "/" + action, "POST", action === "resend" || action === "reopen" && m.invited ? notice :
    () => action === "close" ? words.membershipClosed : words.membershipOpened, m.revision, undefined, m.self && action === "close");
}
</script>

<template>
  <template v-if="!draft">
    <form @submit.prevent="$emit('search', { ...query })">
      <label>{{ words.nameOrEmail }} <input type="search" v-model="query.search"></label>
      <label>{{ words.status }} <select v-model="query.status">
        <option value="">{{ words.all }}</option>
        <option v-for="(name, key) in states" :key :value="key">{{ name }}</option>
      </select></label>
      <button>{{ words.search }}</button>
    </form>
    <button @click="invite">{{ words.invite }}</button>
    <ul>
      <li v-for="m in rows" :key="m.id">
        <button @click="open(m)"><bdi>{{ words.edit({ name: visible(m.name) }) }}</bdi></button>
        <bdi>{{ visible(m.email) }}</bdi> · {{ label(states, m.status) }} ·
        <bdi>{{ visible(profiles.find(p => p.id === m.profile)?.name ?? words.unknownProfile) }}</bdi>
        <span v-for="g in groups.filter(g => m.groups.includes(g.id))" :key="g.id"> · <bdi>{{ visible(g.name) }}</bdi></span>
      </li>
    </ul>
  </template>
  <template v-else>
    <p v-if="draft.id"><bdi>{{ visible(draft.name) }}</bdi> · <bdi>{{ visible(draft.email) }}</bdi> · {{ label(states, draft.status) }}</p>
    <p v-if="draft.status === 'Disabled'">{{ words.disabled }}</p>
    <template v-else>
      <form v-if="draft.status !== 'Closed'" @submit.prevent="submit(draft)">
        <template v-if="!draft.id">
          <label>{{ words.name }} <input required v-model="draft.name"></label>
          <label>{{ words.emailAddress }} <input required type="email" v-model="draft.email"></label>
        </template>
        <label>{{ words.profile }} <select required v-model="draft.profile">
          <option disabled :value="0">{{ words.chooseAProfile }}</option>
          <option v-for="p in profiles" :key="p.id" :value="p.id" dir="auto">{{ visible(p.name) }}</option>
        </select></label>
        <fieldset>
          <legend>{{ words.groups }}</legend>
          <label v-for="g in groups.filter(g => g.kind === 'custom')" :key="g.id">
            <input type="checkbox" v-model="draft.groups" :value="g.id"> <bdi>{{ visible(g.name) }}</bdi>
          </label>
        </fieldset>
        <button :disabled="!draft.profile">{{ draft.id ? words.saveMember : words.sendInvitation }}</button>
      </form>
      <button v-if="draft.status === 'ActivationSent'" @click="act(draft, 'resend')">{{ words.sendAgain }}</button>
      <button v-if="['ActivationSent', 'Active'].includes(draft.status)" @click="act(draft, 'close')">{{ words.close }}</button>
      <button v-if="draft.status === 'Closed'" @click="act(draft, 'reopen')">{{ words.openAgain }}</button>
    </template>
    <button @click="open()">{{ words.backToPeople }}</button>
  </template>
</template>
