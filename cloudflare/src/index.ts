import {
  createGeminiDecisionsRunner,
  runGymEquipmentScan,
  type DecisionsRunner,
} from "./gemini-decisions";
import type { SyncRequestHttp, SyncOpRpc, VisionScanRequest } from "./schema";
import { UserLiftingDO } from "./user-lifting-do";

export { UserLiftingDO };

export type WorkerRuntimeEnv = Omit<Env, "GEMINI_API_KEY"> & {
  GEMINI_API_KEY?: string;
  API_AUTH_TOKEN?: string;
};

/** Parses the request body, or returns null when it isn't valid JSON. */
async function readJson<T>(request: Request): Promise<Partial<T> | null> {
  try {
    return (await request.json()) as Partial<T> | null;
  } catch {
    return null;
  }
}

export function createWorkerHandler(deps?: { decisionsRunner?: DecisionsRunner }) {
  return {
    async fetch(request: Request, env: WorkerRuntimeEnv): Promise<Response> {
      const url = new URL(request.url);

      if (url.pathname === "/health" && request.method === "GET") {
        return Response.json({
          ok: true,
          service: "anyset-api",
          timestamp: Date.now(),
        });
      }

      // Without a token anyone who finds the URL could read and change the data, so refuse.
      if (!env.API_AUTH_TOKEN) {
        return Response.json(
          {
            error: "missing_api_auth_token",
            hint: "Set API_AUTH_TOKEN via wrangler secret put API_AUTH_TOKEN",
          },
          { status: 503 },
        );
      }
      if (request.headers.get("authorization") !== `Bearer ${env.API_AUTH_TOKEN}`) {
        return Response.json({ error: "unauthorized" }, { status: 401 });
      }

      const userId = request.headers.get("x-anyset-user-id")?.trim() || "default-user";

      if (url.pathname === "/sync" && request.method === "POST") {
        const body = await readJson<SyncRequestHttp>(request);
        if (!body?.client_id || typeof body.last_seq !== "number" || !Array.isArray(body.ops)) {
          return Response.json(
            { error: "invalid_sync_payload", expected: "{ client_id, last_seq, ops[] }" },
            { status: 400 },
          );
        }

        const rpcOps: SyncOpRpc[] = body.ops.map((op) => ({
          op_id: op.op_id,
          client_id: op.client_id || body.client_id!,
          entity_type: op.entity_type,
          action: op.action,
          payload_json: op.payload_json ?? JSON.stringify(op.payload ?? {}),
          created_at: op.created_at,
        }));

        const stub = env.USER_LIFTING_DO.getByName(userId);
        const result = await stub.syncOps({
          client_id: body.client_id,
          last_seq: body.last_seq,
          ops: rpcOps,
        });
        return Response.json(result);
      }

      if (url.pathname === "/snapshot" && request.method === "GET") {
        const stub = env.USER_LIFTING_DO.getByName(userId);
        const snapshot = await stub.getSnapshot();
        return Response.json(snapshot);
      }

      if (url.pathname === "/vision/scan" && request.method === "POST") {
        const body = await readJson<VisionScanRequest>(request);
        if (!Array.isArray(body?.frames) || body.frames.length === 0) {
          return Response.json(
            { error: "invalid_scan_payload", expected: "{ frames: [{ mime_type, data_base64 }] }" },
            { status: 400 },
          );
        }

        const runner =
          deps?.decisionsRunner ??
          (env.GEMINI_API_KEY ? createGeminiDecisionsRunner(env.GEMINI_API_KEY) : null);
        if (!runner) {
          return Response.json(
            { error: "missing_gemini_api_key", hint: "Set GEMINI_API_KEY via wrangler secret put GEMINI_API_KEY" },
            { status: 503 },
          );
        }

        const scanResult = await runGymEquipmentScan(body.frames, runner);

        // Opt-in storage of scan metadata for precision/recall evaluation
        if (body.store_for_eval && env.ANYSET_MEDIA) {
          const key = `eval/${userId}/${Date.now()}-${body.location_id ?? "unknown"}.json`;
          await env.ANYSET_MEDIA.put(key, JSON.stringify(scanResult), {
            httpMetadata: { contentType: "application/json" },
          });
        }

        return Response.json(scanResult);
      }

      return Response.json({ error: "not_found" }, { status: 404 });
    },
  };
}

export default createWorkerHandler();
