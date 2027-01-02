<script setup lang="ts">
import { words as section } from "./i18n";
import { dateTime } from "./display";
import { visible } from "./switch";
import type { Grant, Save } from "./members";

const words = section("sharedAccess");

const props = defineProps<{ rows: Grant[]; save: Save }>();
function permission(g: Grant) {
  const permissions: Record<string, (values: { agent: string; principal: string }) => string> = words.permissions;
  const person = (p: Grant["agent"]) => visible(p.name ?? p.id) + " " + visible(p.email ?? "");
  const agent = person(g.agent), principal = person(g.principal);
  return Object.hasOwn(permissions, g.permission) ? permissions[g.permission]({ agent, principal })
    : [agent, visible(g.permission), principal].join(" · ");
}
function end(g: Grant) {
  if (confirm(words.endThisSharedAccess)) props.save("grants/" + g.id, "DELETE", () => words.sharedAccessEnded, g.revision);
}
</script>

<template>
  <ul>
    <li v-for="g in rows" :key="g.id">
      <bdi>{{ permission(g) }}</bdi>
      {{ g.start ? words.start({ date: dateTime(new Date(g.start)) }) : words.noStartDate }} ·
      {{ g.end ? words.end({ date: dateTime(new Date(g.end)) }) : words.noEndDate }}
      <button @click="end(g)">{{ words.endGrant }}</button>
    </li>
  </ul>
</template>
