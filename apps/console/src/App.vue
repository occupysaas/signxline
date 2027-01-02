<script setup lang="ts">
import { words as section } from "./i18n";
import { allowed } from "./rights";
import { computed, nextTick, onMounted, onUnmounted, ref } from "vue";
import { accept, cancelSaves, clearSession, finish, logout, LostSession, probe, session, step, switchAccount, type Session } from "./api";
import { dirty, flushAll, keep, resetSettings } from "./queue";
import { localInstant } from "./display";
import { leaveGuard, mayLeave, visible } from "./switch";
import { base, done, ended, first, leave, longest, openVisit, shown, visiting, waiting } from "./visit";
import Language from "./Language.vue";
import Banner from "./Banner.vue";
import Progress from "./Progress.vue";
import SessionBar from "./Session.vue";

import List from "./List.vue";
import { common } from "./format";

import Brands from "./Brands.vue";
import Desktop from "./Desktop.vue";
import Keys from "./Keys.vue";
import Members from "./Members.vue";
import Operator from "./Operator.vue";

const words = section("app");
const identity = ref<Session>();
const managing = ref<{ page: "brands" | "members" | "desktop" | "keys" | "operator"; scope: string }>();
const page = computed(() => {
  const user = identity.value, open = managing.value;
  if (!visit && !shown.value && !user?.visit && open && user?.scope === open.scope && user.rights.includes(open.page))
    return open.page;
});
function leaveSettings() {
  managing.value = undefined;
  resetSettings();
}
async function closeSettings() {
  const link = page.value === "members" ? "manage-people" : page.value === "desktop" ? "connect-desktop"
    : page.value === "keys" ? "manage-keys" : page.value === "operator" ? "all-accounts" : "manage";
  leaveSettings();
  await nextTick();
  document.getElementById(link)?.focus();
}
const failed = ref(false);
const unavailable = ref(false);

const visit = visiting();
const over = ref<keyof typeof common.ends>();
const ending = ref<string>();
const exitFailed = ref(false);
const busy = ref(false);
// Nothing can be typed that would be lost on the way out.
const moving = ref(false);
const unsaved = ref(false);
// A visit doesn't depend on the login.
const channel = typeof BroadcastChannel === "function" ? new BroadcastChannel(visit ? base() : "console") : undefined;
let switching: Promise<Session> | undefined;
let generation = 0;
let expiry: number | undefined;
let until: number | undefined;
let scope: string | undefined;
let at: Session["step"];
let since = 0;
const signedOut = ref(false);
const signingOut = ref(false);
const logoutFailed = ref(false);

function clearView() {
  generation++;
  clearTimeout(expiry);
  clearTimeout(until);
  ending.value = undefined;
  identity.value = undefined;
  // Whatever is still under way belongs to the view that is gone.
  busy.value = moving.value = false;
}

function clear() {
  clearView();
  if (!signingOut.value && !logoutFailed.value) clearSession();
}

function lost() {
  if (visit && identity.value && !done()) return void recover(identity.value.step);
  end();
}

function end() {
  // Whoever left by themselves was asked. This was another tab, or time.
  if (visit && !done() && dirty()) unsaved.value = true;
  keep();
  // Its other tabs lead back too.
  if (visit && done()) channel?.postMessage(null);
  clear();
  if (visit) void leave(unsaved.value).then(how => {
    if (how === "offline") unavailable.value = true;
    else if (how !== "left") over.value = how;
  });
  else failed.value = true;
}

/** Another tab may have taken the visit to its other step, where less is allowed. */
async function recover(before: Session["step"]) {
  const request = generation;
  try {
    const now = await probe();
    if (request !== generation) return;
    // The page can't go on with what it is still allowed.
    if (now.step === before) ended(await finish("error"));
    if (request !== generation) return;
    if (done()) return end();
    adopt(now);
  } catch (error) {
    if (request !== generation) return;
    if (error instanceof LostSession) end();
    else offline();
  }
}

/** Without an answer nobody knows whether it is over. */
function offline() {
  clear();
  unavailable.value = true;
}

const notice = 5 * 60 * 1000;
function adopt(user: Session) {
  accept(user);
  const remaining = Date.parse(user.expiresAt) - Date.now();
  // Another tab took the visit to its other step. What was typed for this one ends here.
  if (at !== undefined && at !== user.step) {
    if (dirty()) unsaved.value = true;
    keep();
  }
  at = user.step;
  if (scope !== user.scope) since = Date.now();
  // No visit lasts longer, whatever this page is told or not told.
  keep(user.scope, visit ? since + longest - Date.now() : remaining);
  scope = user.scope;
  if (visit) openVisit(user);
  identity.value = user;
  if (managing.value && !page.value) leaveSettings();
  clearTimeout(expiry);
  ending.value = undefined;
  if (!visit) expiry = window.setTimeout(lost, remaining);
  else {
    // Also when a request hangs, nothing stays longer than the server allowed.
    clearTimeout(until);
    until = window.setTimeout(atEnd, remaining);
    if (remaining > notice) expiry = window.setTimeout(look, remaining - notice);
    else ending.value = user.expiresAt;
  }
}

function atEnd() {
  clearView();
  clearSession();
  cancelSaves();
  void look();
}

/** Changes have kept a visit open for longer than it said. */
async function look() {
  const request = generation;
  try {
    const user = await probe();
    if (request !== generation) return;
    if (Date.parse(user.expiresAt) > Date.now()) adopt(user);
    else end();
  } catch (error) {
    if (request !== generation) return;
    if (error instanceof LostSession) end();
    else if (!identity.value) offline();
    else expiry = window.setTimeout(look, 30_000);
  }
}

/** Nothing is left unsaved without asking. */
async function settled(save = true) {
  if (save) await flushAll();
  return mayLeave(dirty(), dirty() && window.confirm(common.abandon));
}

async function go(how: "forward" | "back" | "activity" | "save" | "cancel") {
  if (busy.value) return;
  busy.value = true;
  unsaved.value = false;
  moving.value = how !== "activity";
  exitFailed.value = false;
  const request = generation;
  try {
    if (how !== "activity" && !await settled(how !== "cancel")) return;
    if (request !== generation) return;
    if (how === "save" || how === "cancel") {
      ended(await finish(how));
      if (request === generation) end();
    } else {
      const user = await step(how);
      if (request !== generation) return;
      if (how !== "activity") keep();
      adopt(user);
    }
  } catch (error) {
    if (request !== generation) return;
    if (error instanceof LostSession) lost();
    else exitFailed.value = true;
  } finally {
    if (request === generation) busy.value = moving.value = false;
  }
}

/** The visitor has left the envelope that the visit began with. */
const returns = () => shown.value?.start === "draft" && shown.value.canReturn;
function left() {
  if (returns()) void go("save");
  else first.value = undefined;
}

function check() {
  return load();
}

async function load(accountId?: string) {
  clearView();
  if (accountId) keep();
  if (signingOut.value || logoutFailed.value) return;
  if (document.hidden) void flushAll();
  if (document.hidden || signedOut.value || over.value) return clearSession();
  cancelSaves();
  failed.value = unavailable.value = false;
  const request = generation;
  try {
    if (accountId) {
      switching = switchAccount({ accountId }).then(user => {
        channel?.postMessage(null);
        return user;
      });
    }
    const expected = switching && await switching;
    if (request !== generation) return;
    const user = accountId && expected ? expected : await session();
    if (request !== generation) return;
    if (expected && (user.account !== expected.account || user.scope !== expected.scope)) {
      switching = undefined;
      return lost();
    }
    const remaining = Date.parse(user.expiresAt) - Date.now();
    if (!(remaining > 0) || (!expected && scope && user.scope !== scope)) return lost();
    switching = undefined;
    adopt(user);
  } catch (error) {
    if (request !== generation) return;
    // Without an answer the session may still be good. Unsaved edits wait for the retry.
    if (error instanceof LostSession || accountId || switching || !(visit || dirty())) {
      switching = undefined;
      lost();
    } else offline();
  }
}

async function signOut() {
  signingOut.value = true;
  logoutFailed.value = false;
  clearView();
  try {
    await logout();
    keep();
    channel?.postMessage(null);
    clearSession();
    signedOut.value = true;
  } catch {
    logoutFailed.value = true;
  } finally {
    signingOut.value = false;
  }
}

function restore(event: PageTransitionEvent) {
  if (event.persisted) void check();
}

const guard = leaveGuard(dirty);
onMounted(() => {
  window.addEventListener("beforeunload", guard);
  if (channel) channel.onmessage = () => {
    if (visit) return void (identity.value && look());
    scope = undefined;
    void check();
  };
  document.addEventListener("visibilitychange", check);
  window.addEventListener("pagehide", clear);
  window.addEventListener("pageshow", restore);
  void check();
});
onUnmounted(() => {
  window.removeEventListener("beforeunload", guard);
  keep();
  channel?.close();
  document.removeEventListener("visibilitychange", check);
  window.removeEventListener("pagehide", clear);
  window.removeEventListener("pageshow", restore);
  clearSession();
  clearView();
});
</script>

<template>
  <a href="#main">{{ common.skip }}</a>
  <header :class="{ visit: identity && shown }">
    <Banner v-if="identity && shown" :visit="shown" />
    <SessionBar v-else-if="identity" :identity="identity" :dirty="dirty()" @switch="load" @logout="signOut">
      <strong><bdi>{{ visible(identity.name ?? "") }}</bdi></strong>
      <bdi>{{ identity.account }}</bdi>
    </SessionBar>
    <Language />
  </header>
  <main id="main" tabindex="-1">
    <h1>{{ common.title }}</h1>
    <div role="status">
      <p v-if="logoutFailed">{{ common.logoutFailed }} <button @click="signOut">{{ common.retry }}</button></p>
      <p v-else-if="unavailable">{{ common.unavailable }} <button @click="check">{{ common.retryLoad }}</button></p>
      <p v-else-if="over"><template v-if="unsaved">{{ common.unsaved }} </template><a v-if="waiting" :href="waiting">{{ common.exits.return }}</a><template v-else>{{ common.ends[over] }}</template></p>
      <p v-else-if="failed || signedOut">{{ signedOut ? common.signedOut : common.failed }} <a href="/console/login">{{ common.login }}</a></p>
      <p v-else-if="identity && !identity.account">{{ common.noAccount }}</p>
      <p v-else-if="!identity">{{ signingOut ? common.signingOut : common.loading }}</p>
    </div>
    <div v-if="identity && shown" class="exits">
      <p v-if="ending" role="alert">{{ common.ending({ at: localInstant(ending) }) }} <button :disabled="busy" @click="go('activity')">{{ common.stay }}</button></p>
      <p v-if="unsaved" role="alert">{{ common.unsaved }}</p>
      <p v-if="exitFailed" role="alert">{{ common.exitFailed }}</p>
      <button v-if="shown.steps.includes('back')" :disabled="busy" @click="go('back')">{{ common.exits.back }}</button>
      <button v-if="shown.steps.includes('forward')" :disabled="busy" @click="go('forward')">{{ common.exits.continue }}</button>
      <template v-if="shown.canReturn">
        <button v-if="shown.kind === 'console'" :disabled="busy" @click="go('save')">{{ common.exits.return }}</button>
        <template v-else>
          <button v-if="shown.exits.includes('save')" :disabled="busy" @click="go('save')">{{ shown.continues && !shown.steps.includes('forward') ? common.exits.continue : common.exits.save }}</button>
          <button v-if="shown.exits.includes('cancel')" :disabled="busy" @click="go('cancel')">{{ common.exits.cancel }}</button>
        </template>
      </template>
    </div>
    <div :inert="moving">
    <template v-if="identity && !shown && !visit && !identity.visit">
      <Members v-if="page === 'members'" :key="identity.scope"
        :mail="!!identity.mail" @lost="lost" @refresh="leaveSettings(); check()" @close="closeSettings" />
      <Brands v-else-if="page === 'brands'" :key="identity.scope"
        @lost="lost" @close="closeSettings" />
      <Desktop v-else-if="page === 'desktop'" :key="identity.scope"
        @lost="lost" @close="closeSettings" />
      <Keys v-else-if="page === 'keys'" :key="identity.scope"
        @lost="lost" @close="closeSettings" />
      <Operator v-else-if="page === 'operator'" :key="identity.scope"
        @lost="lost" @close="closeSettings" />
      <template v-else>
        <a v-if="identity.rights.includes('operator')" id="all-accounts" href="#operator" @click.prevent="managing = { page: 'operator', scope: identity.scope }">{{ words.allAccounts }}</a>{{ " " }}
        <a v-if="identity.rights.includes('brands')" id="manage" href="#brands" @click.prevent="managing = { page: 'brands', scope: identity.scope }">{{ words.manageBrands }}</a>{{ " " }}
        <a v-if="identity.rights.includes('members')" id="manage-people" href="#people" @click.prevent="managing = { page: 'members', scope: identity.scope }">{{ words.managePeople }}</a>{{ " " }}
        <a v-if="identity.rights.includes('keys')" id="manage-keys" href="#keys" @click.prevent="managing = { page: 'keys', scope: identity.scope }">{{ words.integrationKeys }}</a>{{ " " }}
        <a v-if="identity.rights.includes('desktop')" id="connect-desktop" href="#desktop" @click.prevent="managing = { page: 'desktop', scope: identity.scope }">{{ words.connectTheDesktopApp }}</a>
      </template>
    </template>
    <List v-if="identity?.account && allowed(identity.rights, 'list') && !page" :can-create="allowed(identity.rights, 'create')" :key="identity.scope"
      :start="first" :returns="returns()" @left="left" @lost="lost" />
    <Progress v-else-if="identity && shown?.targetId" :id="shown.targetId" :key="identity.step" @lost="lost" />
    </div>
  </main>
</template>
