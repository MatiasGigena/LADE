import assert from "node:assert/strict";
import { test } from "node:test";
import { decode } from "./reference/protocol.ts";
import { BUNDLE, isServiceToWorker, isWorkerToService, parseId } from "../src/schema.ts";
import { decodeWorkerFrame } from "../src/worker/contract.ts";
import { decoder, encode, encodeWorkerBody } from "./reference/framing.ts";
import { boundedJson, MAX_NODES, WireError } from "../src/json.ts";

test("downstream backpressure stops before later frames", () => {
  for (const framing of ["client", "worker"] as const) {
    const hello = encode(decode(Buffer.from(JSON.stringify({ protocol: 1, bundle: BUNDLE, body: { kind: "hello" } }))), framing);
    const wire = Buffer.concat([hello, hello]);
    const frames = decoder(framing, decode);
    let calls = 0;
    assert.throws(() => frames.push(wire, () => { calls++; throw new WireError("limit_reached"); }), { code: "limit_reached" });
    assert.equal(calls, 1);
    assert.throws(() => frames.push(wire, () => {}), { code: "closed" });
  }
});

test("worker API distinguishes directions and rejects client bodies", () => {
  const start = decodeWorkerFrame(encodeWorkerBody({ kind: "session.abort" }).subarray(0, -1));
  assert.ok(isServiceToWorker(start.body));
  assert.equal(isWorkerToService(start.body), false);
  assert.throws(() => decodeWorkerFrame(Buffer.from(JSON.stringify({ protocol: 1, bundle: BUNDLE, body: { kind: "hello" } }))), { code: "invalid_schema" });
  assert.throws(() => parseId("ABCDEF00-0000-4000-8000-000000000000"), { code: "invalid_schema" });
});

test("a trailing or dangling array comma is invalid_json even when the node budget is spent", () => {
  const inner = `[${Array.from({ length: 380 }, () => "0").join(",")}]`;
  const body = Array.from({ length: 43 }, () => inner).join(",");
  assert.equal(1 + 43 * 381, MAX_NODES);
  assert.doesNotThrow(() => boundedJson(Buffer.from(`[${body}]`)));
  assert.throws(() => boundedJson(Buffer.from(`[${body},]`)), { code: "invalid_json" });
  assert.throws(() => boundedJson(Buffer.from(`[${body}, ]`)), { code: "invalid_json" });
  assert.throws(() => boundedJson(Buffer.from(`[${body},`)), { code: "invalid_json" });
  assert.throws(() => boundedJson(Buffer.from(`[${body},0]`)), { code: "limit_reached" });
});
