<script setup lang="ts">
import { words as section } from "./i18n";
import { visible } from "./switch";
import { discard, editor, type Group, type Profile, type Save } from "./members";

const words = section("groups");

const props = defineProps<{ groups: Group[]; profiles: Profile[]; brands: { id: string; name: string }[]; save: Save }>();
const { draft, open } = editor<Group>();
function submit(g: Group) {
  props.save(g.id ? "groups/" + g.id : "groups", g.id ? "PATCH" : "POST", () => words.groupSaved, g.revision,
    { name: g.kind === "custom" ? g.name : undefined, profile: g.profile,
      brands: props.brands.length ? g.brands : undefined });
}
function remove(g: Group) {
  if (discard() && confirm(words.confirmDelete))
    props.save("groups/" + g.id, "DELETE", () => words.groupDeleted, g.revision);
}
</script>

<template>
  <template v-if="!draft">
    <button @click="open({ id: 0, kind: 'custom', name: '', profile: null, members: 0, revision: '', brands: [] })">{{ words.newGroup }}</button>
    <ul>
      <li v-for="g in groups" :key="g.id">
        <bdi v-if="g.kind === 'administrators'">{{ visible(g.name) }}</bdi>
        <button v-else @click="open(g)"><bdi>{{ words.edit({ name: visible(g.name) }) }}</bdi></button>
        · {{ words.members({ count: g.members }) }} · <bdi>{{ visible(profiles.find(p => p.id === g.profile)?.name ?? words.noProfile) }}</bdi>
      </li>
    </ul>
  </template>
  <template v-else>
    <form @submit.prevent="submit(draft)">
      <label v-if="draft.kind === 'custom'">{{ words.groupName }} <input required v-model="draft.name"></label>
      <bdi v-else>{{ visible(draft.name) }}</bdi>
      <label>{{ words.profile }} <select v-model="draft.profile">
        <option :value="null">{{ words.noProfile }}</option>
        <option v-for="p in profiles.filter(p => !p.admin)" :key="p.id" :value="p.id" dir="auto">{{ visible(p.name) }}</option>
      </select></label>
      <fieldset v-if="brands.length && draft.brands">
        <legend>{{ words.brands }}</legend>
        <p>{{ words.brandHelp }}</p>
        <label v-for="b in brands" :key="b.id" class="choice"><input type="checkbox" v-model="draft.brands" :value="b.id"> <bdi>{{ visible(b.name) }}</bdi></label>
      </fieldset>
      <button>{{ words.saveGroup }}</button>
    </form>
    <button v-if="draft.id && draft.kind === 'custom'" @click="remove(draft)">{{ words.deleteGroup }}</button>
    <button @click="open()">{{ words.backToGroups }}</button>
  </template>
</template>

<style scoped>
.choice { display: flex; align-items: center; gap: .5rem; }
.choice input { flex: none; margin: 0; }
</style>
