import { expect, test, vi } from "vitest";
import { h, ref } from "vue";

import { mount, settle } from "../test/server.ts";
import Modal from "./Modal.vue";

function open() {
  const shown = ref(false);
  const modal = () => h(Modal, { title: "A title", onClose: () => (shown.value = false) }, () => h("p", "Text"));
  const place = mount({
    render: () => [h("button", { onClick: () => (shown.value = true) }, "Open"), shown.value ? modal() : null],
  });
  const button = place.querySelector("button")!;
  button.focus();
  return { place, button, shown };
}

test("it is modal, has a name and takes the focus, and gives it back", async () => {
  // What `showModal` does, the browser tests look at: focus stays inside.
  const show = vi.spyOn(HTMLDialogElement.prototype, "showModal");
  const { place, button } = open();
  button.click();
  await settle();
  const dialog = place.querySelector("dialog")!;
  expect(show).toHaveBeenCalledOnce();
  const name = document.getElementById(dialog.getAttribute("aria-labelledby")!);
  expect(name?.textContent).toBe("A title");
  expect(document.activeElement).toBe(name);

  // Escape.
  const cancel = new Event("cancel", { cancelable: true });
  dialog.dispatchEvent(cancel);
  await settle();
  expect(cancel.defaultPrevented).toBe(true);
  expect(place.querySelector("dialog")).toBeNull();
  expect(document.activeElement).toBe(button);
});

test("a dialog that the browser closed by itself comes back while it is needed", async () => {
  const place = mount(Modal, { title: "A title" });
  const dialog = place.querySelector("dialog")!;
  dialog.close();
  await settle();
  expect(dialog.open).toBe(true);
});

test("a browser that knows no modal dialogs shows it all the same", async () => {
  vi.spyOn(HTMLDialogElement.prototype, "showModal").mockImplementation(undefined as never);
  Object.defineProperty(HTMLDialogElement.prototype, "showModal", { value: undefined, configurable: true });
  const place = mount(Modal, { title: "A title" });
  expect(place.querySelector("dialog")?.hasAttribute("open")).toBe(true);
});
