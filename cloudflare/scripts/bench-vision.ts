/**
 * Phase 0 Gemini Decision 2 Gym-Equipment Scan Benchmark CLI.
 *
 * Usage:
 *   GEMINI_API_KEY=... npm run bench:vision -- /path/to/gym1.jpg /path/to/gym2.jpg
 */
import { readFileSync } from "node:fs";
import { extname } from "node:path";
import {
  createGeminiDecisionsRunner,
  runGymEquipmentScan,
} from "../src/gemini-decisions.ts";
import type { ScanFrameInput } from "../src/schema.ts";

const apiKey = process.env.GEMINI_API_KEY;
const files = process.argv.slice(2);

if (!apiKey) {
  console.error("Missing GEMINI_API_KEY environment variable.");
  process.exit(1);
}
if (files.length === 0) {
  console.error("Usage: GEMINI_API_KEY=... npm run bench:vision -- <photo1.jpg> [photo2.jpg ...]");
  process.exit(1);
}

const mimeFor = (path: string): ScanFrameInput["mime_type"] => {
  const ext = extname(path).toLowerCase();
  if (ext === ".png") return "image/png";
  if (ext === ".webp") return "image/webp";
  return "image/jpeg";
};

const frames: ScanFrameInput[] = files.map((file) => ({
  mime_type: mimeFor(file),
  data_base64: readFileSync(file).toString("base64"),
}));

const runner = createGeminiDecisionsRunner(apiKey);
const result = await runGymEquipmentScan(frames, runner);

console.log(
  JSON.stringify(
    {
      model: result.model,
      latency_ms: result.latency_ms,
      frame_count: result.frame_count,
      environment_class: result.environment_class,
      dumbbell_cap: result.dumbbell_cap,
      auto_added: result.auto_added.map((x) => ({
        id: x.equipment_id,
        p: Number(x.probability.toFixed(3)),
      })),
      verify: result.verify.map((x) => ({
        id: x.equipment_id,
        p: Number(x.probability.toFixed(3)),
      })),
      not_seen_count: result.not_seen.length,
    },
    null,
    2,
  ),
);
