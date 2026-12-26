import { randomUUID } from "node:crypto";
import type { Counter, Id, ServiceToWorker, WorkerBody } from "./dto.ts";
import { WireError } from "./json.ts";
import type { JsonObject, JsonValue } from "./json.ts";

export const VERSION = 1;

export const BUNDLE = "0.2.0";

export const MAX_ITEM_TEXT_BYTES = 192 * 1024;

export interface Schema {
  $ref?: string;
  oneOf?: Schema[];
  const?: JsonValue;
  enum?: JsonValue[];
  type?: string;
  properties?: Record<string, Schema>;
  required?: string[];
  items?: Schema;
  minItems?: number;
  maxItems?: number;
  minLength?: number;
  maxLength?: number;
  format?: string;
}

export interface Contract { root: Schema; definitions: Record<string, Schema> }

export function isRecord(value: JsonValue | undefined): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isString<Value>(value: Value): value is Value & string {
  return typeof value === "string";
}

const U64_MAX = 2n ** 64n - 1n;

const DECIMAL = /^(?:0|[1-9][0-9]{0,19})$/;

const UUID_V4 = /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

const SHA256_HEX = /^[0-9a-f]{64}$/;

const FORMATS = new Map<string, (value: string) => boolean>([
  ["uuid-v4", value => UUID_V4.test(value)],
  ["u64", value => DECIMAL.test(value) && BigInt(value) <= U64_MAX],
  ["sha256", value => SHA256_HEX.test(value)],
]);

function matchesFormat(value: string, kind: string): boolean {
  return FORMATS.get(kind)?.(value) ?? false;
}

function codePoints(value: string): number {
  let count = 0;

  for (const _ of value) count++;

  return count;
}

function matchesObject(value: JsonValue, definition: Schema, contract: Contract): boolean {
  const properties = definition.properties;
  const required = definition.required;

  return properties !== undefined && required !== undefined && isRecord(value) &&
    required.every(key => Object.hasOwn(value, key)) &&
    Object.keys(value).every(key => {
      const property = Object.hasOwn(properties, key) ? properties[key] : undefined;
      const entry = value[key];

      return property !== undefined && entry !== undefined && matches(entry, property, contract);
    });
}

function matchesArray(value: JsonValue, definition: Schema, contract: Contract): boolean {
  const items = definition.items;

  return items !== undefined && definition.maxItems !== undefined && Array.isArray(value) &&
    value.length <= definition.maxItems && value.length >= (definition.minItems ?? 0) &&
    value.every(item => matches(item, items, contract));
}

function matchesString(value: JsonValue, definition: Schema): boolean {
  if (!isString(value)) return false;
  const { minLength, maxLength } = definition;

  if (minLength !== undefined || maxLength !== undefined) {
    const count = codePoints(value);

    if (count < (minLength ?? 0) || (maxLength !== undefined && count > maxLength)) return false;
  }

  return definition.format === undefined || matchesFormat(value, definition.format);
}

function matchesType(value: JsonValue, definition: Schema, contract: Contract): boolean {
  switch (definition.type) {
    case "object": return matchesObject(value, definition, contract);
    case "array": return matchesArray(value, definition, contract);
    case "string": return matchesString(value, definition);
    case "boolean": return value === true || value === false;
    default: return false;
  }
}

export function matches(value: JsonValue, definition: Schema, contract: Contract): boolean {
  if (definition.$ref) {
    const referenced = contract.definitions[definition.$ref.slice("#/$defs/".length)];

    return referenced !== undefined && matches(value, referenced, contract);
  }

  if (definition.oneOf) return definition.oneOf.filter(choice => matches(value, choice, contract)).length === 1;

  if (Object.hasOwn(definition, "const")) return value === definition.const;

  if (definition.enum) return definition.enum.includes(value);

  return matchesType(value, definition, contract);
}

export function versioned(value: JsonValue): JsonObject {
  if (!isRecord(value) || value.protocol !== VERSION || value.bundle !== BUNDLE) throw new WireError("version_mismatch");

  return value;
}

// Every service-to-worker kind, checked against the generated union: a new kind fails type-checking until it is listed.
const SERVICE_KINDS = {
  "worker.start": true,
  "input.deliver": true,
  "session.abort": true,
  "worker.shutdown": true,
  "session.command": true,
  "ui.respond": true,
} as const satisfies Record<ServiceToWorker["kind"], true>;

export function isServiceToWorker(body: WorkerBody): body is ServiceToWorker {
  return Object.hasOwn(SERVICE_KINDS, body.kind);
}

export function parseId(text: string): Id {
  if (!matchesFormat(text, "uuid-v4")) throw new WireError("invalid_schema");

  // SAFETY: the uuid-v4 format check above is the brand's defining invariant.
  return text as Id;
}

export function newId(): Id {
  return parseId(randomUUID());
}

export function counter(value: number): Counter {
  if (!Number.isSafeInteger(value) || value < 0) throw new WireError("invalid_schema");

  // SAFETY: a non-negative safe integer prints as a canonical decimal below 2^64, the brand's defining invariant.
  return String(value) as Counter;
}
