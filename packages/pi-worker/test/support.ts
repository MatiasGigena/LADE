import assert from "node:assert/strict";
import fixtures from "../../../contracts/v1/fixtures.json" with { type: "json" };
import { boundedJson, MAX_ENTRIES, MAX_NODES, WireError } from "../src/json.ts";
import type { WireCode } from "../src/json.ts";
import { BUNDLE, VERSION } from "../src/schema.ts";
import { decodeWorkerFrame, validateWorker } from "../src/worker/contract.ts";
import { LineDecoder } from "../src/worker/wire.ts";
import type { WorkerBody, WorkerEnvelope } from "../src/dto.ts";

interface Source { value?: unknown; text?: string; hex?: string; depth?: number; array?: number; string?: number; nodes?: boolean; padding?: number }

interface Fixture { id: string; mode: string; source: Source; expected: string; contract?: string }

function line(body: Buffer): Buffer { return Buffer.concat([body, Buffer.from("\n")]); }

function encodeWorker(frame: WorkerEnvelope): Buffer {
  validateWorker(frame);
  const body = Buffer.from(JSON.stringify(frame));
  decodeWorkerFrame(body);

  return line(body);
}

export function encodeWorkerBody(body: WorkerBody): Buffer {
  return encodeWorker({ protocol: VERSION, bundle: BUNDLE, body });
}

const VALID = encodeWorkerBody({ kind: "session.abort" });

/** The shared cases the worker takes part in: the bounded parser and the worker contract. */
export const corpus: Fixture[] = fixtures.filter((fixture: Fixture) => fixture.mode === "json" || fixture.contract === "worker");

/** A read size that splits frames across a 64 KiB boundary. */
const LARGE_STRIDE = 64 * 1024 + 1;

export function source(s: Source): Buffer {
  if (s.value !== undefined) return Buffer.from(JSON.stringify(s.value));

  if (s.text !== undefined) return Buffer.from(s.text);

  if (s.hex !== undefined) return Buffer.from(s.hex, "hex");

  if (s.depth !== undefined) return Buffer.from("[".repeat(s.depth) + "0" + "]".repeat(s.depth));

  if (s.array !== undefined) return Buffer.from(JSON.stringify(Array(s.array).fill(0)));

  if (s.string !== undefined) return Buffer.from(JSON.stringify("a".repeat(s.string)));

  if (s.nodes) return Buffer.from(JSON.stringify(Array.from({ length: MAX_NODES / MAX_ENTRIES }, () => Array(MAX_ENTRIES).fill(0))));

  if (s.padding !== undefined) return Buffer.from("{}" + " ".repeat(s.padding - 2));
  throw new Error("unknown fixture recipe");
}

type Outcome = WireCode | "ok";

function outcome(action: () => void): Outcome {
  try {
    action();

    return "ok";
  } catch (error) {
    if (error instanceof WireError) return error.code;
    throw error;
  }
}

function stream(bytes: Buffer, stride: number, expectedCount: number): Outcome {
  const frames = new LineDecoder(decodeWorkerFrame);
  let count = 0;

  return outcome(() => {
    for (let pos = 0; pos < bytes.length; pos += stride) {
      try {
        frames.push(bytes.subarray(pos, pos + stride), message => {
          count++;
          const other = new LineDecoder(decodeWorkerFrame);
          other.push(encodeWorker(message), decoded => assert.deepEqual(decoded, message));
          other.finish();
        });
      } catch (error) {
        assert.ok(error instanceof WireError, "invalid bytes must produce a protocol rejection");
        assert.equal(count, 0, "invalid input must not emit a command");
        assert.equal(outcome(() => frames.push(VALID, () => { count++; })), "closed");
        assert.equal(outcome(() => frames.finish()), "closed");
        assert.equal(count, 0, "a failed connection must not deliver later valid messages");
        throw error;
      }
    }

    frames.finish();
    assert.equal(count, expectedCount);
  });
}

function frameCase(bytes: Buffer): Outcome {
  const decoded = outcome(() => assert.deepEqual(decodeWorkerFrame(bytes), boundedJson(bytes)));
  const wire = Buffer.concat([line(bytes), line(bytes), VALID]);

  for (const stride of [1, 2, 3, 7, LARGE_STRIDE, wire.length]) assert.equal(stream(wire, stride, 3), decoded);

  return decoded;
}

function transportCase(bytes: Buffer): Outcome {
  const [first, ...others] = [1, 3, LARGE_STRIDE, bytes.length].map(stride => stream(bytes, stride, 0));

  for (const result of others) assert.equal(result, first);

  return first ?? assert.fail("no transport stride ran");
}

const MODES = new Map<string, (bytes: Buffer) => Outcome>([
  ["json", bytes => outcome(() => { boundedJson(bytes); })],
  ["frame", frameCase],
  ["transport", transportCase],
]);

export function run(c: Fixture): Outcome {
  const mode = MODES.get(c.mode);

  if (mode === undefined) throw new Error("unknown fixture mode");

  return mode(source(c.source));
}
