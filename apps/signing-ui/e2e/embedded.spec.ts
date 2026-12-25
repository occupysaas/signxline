import { test, expect, button, review, sign } from "./fixtures";

for (const mode of ["top", "frame", "reload", "sandbox", "timeout"]) {
  test.describe(mode, () => {
    test.use({ idle: mode === "timeout" ? 1 : 20 });
    test("returns inside the original browsing context", async ({ page, server }) => {
      const framed = mode !== "top";
      const envelope = await server.send({ embedded: true });
      const view = await envelope.view(framed);
      if (framed) {
        await page.goto(server.parent);
        await page.evaluate(({ view, sandbox }) => {
          const frame = document.createElement("iframe");
          if (sandbox) frame.setAttribute("sandbox", "allow-scripts allow-same-origin allow-forms");
          frame.style.cssText = "position:fixed;inset:0;width:100%;height:100%;border:none";
          frame.src = view;
          document.body.append(frame);
        }, { view, sandbox: mode === "sandbox" });
      } else await page.goto(view);
      const app = framed ? page.frameLocator("iframe") : page;
      await expect(button(app, "I agree")).toBeVisible();
      if (mode !== "timeout") {
        await review(app);
        if (mode === "reload") {
          await expect(sign(app)).toBeVisible();
          const child = page.frames().find(frame => frame.parentFrame())!;
          expect(new URL(child.url()).pathname).toMatch(/^\/signing\/s\//);
          await child.goto(child.url());
        }
        await sign(app).click();
        await app.getByLabel("Your name").fill("Test Signer");
        await button(app, "Adopt").click();
        await button(app, "Finish").click();
      }
      const event = mode === "timeout" ? "session_timeout" : "signing_complete";
      await expect(app.locator("body")).toHaveText("Returned");
      const destination = framed ? page.frames().find(frame => frame.parentFrame())! : page;
      expect(destination.url()).toBe(server.parent + "done?state=keep&event=" + event);
      if (framed) expect(page.url()).toBe(server.parent);
    });
  });
}
