import { expect, test } from "vitest";
import { h, ref } from "vue";

import { mount, settle } from "../test/server.ts";
import Announcer from "./Announcer.vue";

test("one polite region says each new text, and nobody sees it", async () => {
  const text = ref("");
  const place = mount({ render: () => h(Announcer, { text: text.value }) });
  const region = place.querySelector('[role="status"]');
  expect(region?.textContent).toBe("");
  expect(region?.classList).toContain("only-read");
  text.value = "Overview";
  await settle();
  expect(place.querySelector('[role="status"]')).toBe(region);
  expect(region?.textContent).toBe("Overview");
});
