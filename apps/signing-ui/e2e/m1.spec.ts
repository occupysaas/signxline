import { test, expect, button, sign, review, done } from "./fixtures";

test("M1 from create-and-send to a sealed combined PDF", async ({ page, server }) => {
  const envelope = await server.send({ twoDocuments: true });
  await page.goto(await envelope.mail());
  await review(page);
  await sign(page).click();
  await page.getByLabel("Your name").fill("Test Signer");
  await button(page, "Adopt").click();
  await button(page, "Finish").click();
  await done(page);
  await expect.poll(envelope.status).toBe("completed");
  const pdf = await envelope.download("combined");
  expect(pdf.subarray(0, 5).toString()).toBe("%PDF-");
  const bytes = pdf.toString("latin1");
  expect(bytes).toMatch(/\/SubFilter\s*\/ETSI\.CAdES\.detached/);
  const range = /\/ByteRange\s*\[\s*0\s+(\d+)\s+(\d+)\s+(\d+)\s*\]/.exec(bytes);
  expect(range).toBeTruthy();
  const [start, end, tail] = range!.slice(1).map(Number);
  expect(end + tail).toBe(pdf.length);
  expect(bytes.slice(start, end)).toMatch(/^<30[0-9a-f]+>$/i);

  const output = process.env.VALIDATOR_OUTPUT;
  if (output) await envelope.saveCases(output, pdf);
});
