import { env, exports } from "cloudflare:workers";
import { describe, expect, it } from "vitest";
import {
  CANONICAL_EQUIPMENT,
  DECISION_MODEL,
  buildEquipmentDecisionQuestions,
  runGymEquipmentScan,
  type DecisionsRunner,
} from "../src/gemini-decisions";
import { createWorkerHandler } from "../src/index";
import type { SnapshotResponse, SyncOpRpc, SyncResponse } from "../src/schema";

// Matches the binding in vitest.config.ts
const AUTH = { authorization: "Bearer test-token" };

describe("Anyset Cloudflare Worker + UserLiftingDO", () => {
  it("refuses requests without the right token, or when no token is set", async () => {
    const url = "https://anyset.local/snapshot";
    expect((await exports.default.fetch(new Request(url))).status).toBe(401);
    const wrong = new Request(url, { headers: { authorization: "Bearer nope" } });
    expect((await exports.default.fetch(wrong)).status).toBe(401);
    expect((await exports.default.fetch(new Request(url, { headers: AUTH }))).status).toBe(200);

    const unset = { ...env, API_AUTH_TOKEN: undefined };
    const handler = createWorkerHandler();
    const res = await handler.fetch(new Request(url, { headers: AUTH }), unset);
    expect(res.status).toBe(503);
    const health = await handler.fetch(new Request("https://anyset.local/health"), unset);
    expect(health.status).toBe(200);
  });

  it("answers malformed JSON with 400", async () => {
    for (const path of ["/sync", "/vision/scan"]) {
      const res = await exports.default.fetch(
        new Request(`https://anyset.local${path}`, { method: "POST", headers: AUTH, body: "{nope" }),
      );
      expect(res.status).toBe(400);
    }
  });

  it("responds to /health", async () => {
    const res = await exports.default.fetch(new Request("https://anyset.local/health"));
    expect(res.status).toBe(200);
    const body = (await res.json()) as { ok: boolean; service: string };
    expect(body.ok).toBe(true);
    expect(body.service).toBe("anyset-api");
  });

  it("persists locations, weighted bands, and mid-block swaps idempotently in DO SQLite", async () => {
    const userHeader = { "x-anyset-user-id": "user-sync-test", "content-type": "application/json", ...AUTH };
    const now = Date.now();

    const ops = [
      {
        op_id: "op-loc-home",
        client_id: "pixel-9",
        entity_type: "location",
        action: "upsert",
        created_at: now,
        payload: { id: "loc-home", name: "Home Gym", kind: "home", is_default: true },
      },
      {
        op_id: "op-eq-bands",
        client_id: "pixel-9",
        entity_type: "location_equipment",
        action: "upsert",
        created_at: now + 1,
        payload: {
          location_id: "loc-home",
          equipment_id: "resistance_bands",
          available: true,
          load_model: "resistance_bands",
          constraint: {
            allow_stacking: true,
            uses: { standalone: true, assistance: true, cap_boost: true },
            bands: [
              { id: "b1", effective_lb: 15, color_tag: "red", count: 2 },
              { id: "b2", effective_lb: 35, color_tag: null, count: 1 },
            ],
          },
        },
      },
      {
        op_id: "op-session-1",
        client_id: "pixel-9",
        entity_type: "workout_session",
        action: "upsert",
        created_at: now + 1,
        payload: {
          id: "sess-1",
          location_id: "loc-home",
          started_at: now,
          ended_at: null,
          target_duration_min: 45,
          recommended_split: "lower",
          chosen_split: "conditioning",
          include_warmup: true,
          include_plyo: true,
          include_cardio: true,
          include_stretch: false,
          status: "active",
        },
      },
      {
        op_id: "op-set-1-press",
        client_id: "pixel-9",
        entity_type: "workout_set",
        action: "upsert",
        created_at: now + 2,
        payload: {
          id: "set-1",
          block_id: "blk-1",
          exercise_id: "db-bench-press",
          set_index: 0,
          set_kind: "working",
          actual_weight_lb: 110,
          actual_reps: 16,
          actual_rir: 2,
          completed_at: now + 2,
        },
      },
      {
        op_id: "op-set-2-swapped-floor",
        client_id: "pixel-9",
        entity_type: "workout_set",
        action: "upsert",
        created_at: now + 3,
        payload: {
          id: "set-2",
          block_id: "blk-1",
          exercise_id: "dumbbell-floor-press",
          set_index: 1,
          set_kind: "working",
          actual_weight_lb: 110,
          actual_reps: 12,
          actual_rir: 2,
          completed_at: now + 3,
        },
      },
    ];

    // 1. Initial sync from Phone 1
    const res1 = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: userHeader,
        body: JSON.stringify({ client_id: "pixel-9", last_seq: 0, ops }),
      }),
    );
    expect(res1.status).toBe(200);
    const body1 = (await res1.json()) as SyncResponse;
    expect(body1.accepted_count).toBe(5);
    expect(body1.deduped_count).toBe(0);
    expect(body1.latest_seq).toBe(5);
    expect(body1.new_ops).toHaveLength(5);

    // 2. Retry same batch (simulates flaky gym Wi-Fi) -> 100% deduplicated
    const resRetry = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: userHeader,
        body: JSON.stringify({ client_id: "pixel-9", last_seq: 5, ops }),
      }),
    );
    const bodyRetry = (await resRetry.json()) as SyncResponse;
    expect(bodyRetry.accepted_count).toBe(0);
    expect(bodyRetry.deduped_count).toBe(5);
    expect(bodyRetry.new_ops).toHaveLength(0);

    // 3. Snapshot check verifies materialized DO SQLite tables
    const snapRes = await exports.default.fetch(
      new Request("https://anyset.local/snapshot", { headers: userHeader }),
    );
    const snap = (await snapRes.json()) as SnapshotResponse;
    expect(snap.latest_seq).toBe(5);
    expect(snap.locations).toHaveLength(1);
    expect(snap.location_equipment).toHaveLength(1);
    expect(snap.workout_sessions).toHaveLength(1);
    expect(snap.workout_sessions[0]?.chosen_split).toBe("conditioning");
    expect(snap.workout_sessions[0]?.include_plyo).toBe(1);
    expect(snap.workout_sessions[0]?.include_cardio).toBe(1);
    expect(snap.workout_sets).toHaveLength(2);
    expect(snap.workout_sets[0]?.exercise_id).toBe("db-bench-press");
    expect(snap.workout_sets[1]?.exercise_id).toBe("dumbbell-floor-press");
  });

  it("syncs custom_workouts, custom_exercises, session names, LWW conflicts, and >500-op pagination", async () => {
    const userHeader = { "x-anyset-user-id": "user-custom-workouts", "content-type": "application/json", ...AUTH };
    const now = Date.now();

    const cwPayload = {
      id: "cw-garage-upper",
      name: "Garage Upper A",
      location: { mode: "active_location" },
      include_warmup: true,
      include_stretch: false,
      blocks: [],
      created_at: now,
      updated_at: now + 10,
    };
    const cePayload = {
      id: "custom-pendulum-squat",
      spec_json: JSON.stringify({ id: "custom-pendulum-squat", name: "Pendulum Squat" }),
      updated_at: now + 10,
    };

    const res1 = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: userHeader,
        body: JSON.stringify({
          client_id: "pixel-9",
          last_seq: 0,
          ops: [
            {
              op_id: "op-cw-1",
              client_id: "pixel-9",
              entity_type: "custom_workout",
              action: "upsert",
              created_at: now + 10,
              payload: cwPayload,
            },
            {
              op_id: "op-ce-1",
              client_id: "pixel-9",
              entity_type: "custom_exercise",
              action: "upsert",
              created_at: now + 11,
              payload: cePayload,
            },
            {
              op_id: "op-sess-named",
              client_id: "pixel-9",
              entity_type: "workout_session",
              action: "upsert",
              created_at: now + 12,
              payload: {
                id: "sess-named-1",
                location_id: "none",
                name: "Garage Upper A",
                started_at: now + 12,
                ended_at: null,
                target_duration_min: 45,
                recommended_split: "lower",
                chosen_split: "custom",
                include_warmup: true,
                include_plyo: false,
                include_cardio: false,
                include_stretch: false,
                status: "completed",
              },
            },
          ],
        }),
      }),
    );
    expect(res1.status).toBe(200);
    const body1 = (await res1.json()) as SyncResponse;
    expect(body1.accepted_count).toBe(3);

    // Stale custom_workout upsert must not overwrite newer updated_at
    const staleRes = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: userHeader,
        body: JSON.stringify({
          client_id: "tablet-1",
          last_seq: 3,
          ops: [
            {
              op_id: "op-cw-stale",
              client_id: "tablet-1",
              entity_type: "custom_workout",
              action: "upsert",
              created_at: now + 1,
              payload: { ...cwPayload, name: "Stale Name", updated_at: now + 1 },
            },
          ],
        }),
      }),
    );
    expect(staleRes.status).toBe(200);

    const snapRes = await exports.default.fetch(
      new Request("https://anyset.local/snapshot", { headers: userHeader }),
    );
    const snap = (await snapRes.json()) as SnapshotResponse;
    expect(snap.custom_workouts).toHaveLength(1);
    expect(snap.custom_workouts[0]?.name).toBe("Garage Upper A");
    expect(snap.custom_exercises).toHaveLength(1);
    expect(snap.workout_sessions[0]?.name).toBe("Garage Upper A");
    expect(snap.workout_sessions[0]?.location_id).toBe("none");

    // Verify >500-op pagination reports page last seq instead of global MAX(seq)
    const pagUser = { "x-anyset-user-id": "user-pagination-test", "content-type": "application/json", ...AUTH };
    const bulkOps = Array.from({ length: 505 }, (_, i) => ({
      op_id: `op-bulk-${i}`,
      client_id: "seed-device",
      entity_type: "location",
      action: "upsert",
      created_at: now + i,
      payload: { id: `loc-${i}`, name: `Gym ${i}`, kind: "custom", is_default: false },
    }));
    const pushRes = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: pagUser,
        body: JSON.stringify({ client_id: "seed-device", last_seq: 0, ops: bulkOps }),
      }),
    );
    const page1 = (await pushRes.json()) as SyncResponse;
    expect(page1.new_ops).toHaveLength(500);
    expect(page1.latest_seq).toBe(500);

    const page2Res = await exports.default.fetch(
      new Request("https://anyset.local/sync", {
        method: "POST",
        headers: pagUser,
        body: JSON.stringify({ client_id: "fresh-device", last_seq: page1.latest_seq, ops: [] }),
      }),
    );
    const page2 = (await page2Res.json()) as SyncResponse;
    expect(page2.new_ops).toHaveLength(5);
    expect(page2.latest_seq).toBe(505);
  });

  it("removes a deleted session's rows and relays the deletes to other devices", async () => {
    const stub = env.USER_LIFTING_DO.getByName("user-delete-session");
    const op = (entity_type: SyncOpRpc["entity_type"], action: SyncOpRpc["action"], payload: object) => ({
      op_id: crypto.randomUUID(),
      client_id: "phone",
      entity_type,
      action,
      created_at: 1000,
      payload_json: JSON.stringify(payload),
    });

    await stub.syncOps({
      client_id: "phone",
      last_seq: 0,
      ops: [
        op("workout_session", "upsert", { id: "sess-1", location_id: "loc-1" }),
        op("exercise_block", "upsert", {
          id: "blk-1",
          session_id: "sess-1",
          planned_exercise_id: "db-bench-press",
        }),
        op("workout_set", "upsert", {
          id: "set-1",
          block_id: "blk-1",
          exercise_id: "db-bench-press",
        }),
      ],
    });
    // The ops LocalStore::delete_workout_session queues, in order
    const deletes = [
      op("workout_set", "delete", { id: "set-1" }),
      op("exercise_block", "delete", { id: "blk-1" }),
      op("workout_session", "delete", { id: "sess-1" }),
    ];
    await stub.syncOps({ client_id: "phone", last_seq: 3, ops: deletes });

    const snap = await stub.getSnapshot();
    expect(snap.workout_sessions).toHaveLength(0);
    expect(snap.exercise_blocks).toHaveLength(0);
    expect(snap.workout_sets).toHaveLength(0);

    const tablet = await stub.syncOps({ client_id: "tablet", last_seq: 3, ops: [] });
    expect(tablet.new_ops.map((o) => o.op_id)).toEqual(deletes.map((o) => o.op_id));
  });

  it("isolates Durable Object instances per user", async () => {
    const stubA = env.USER_LIFTING_DO.getByName("user-iso-a");
    const stubB = env.USER_LIFTING_DO.getByName("user-iso-b");

    await stubA.syncOps({
      client_id: "phone-a",
      last_seq: 0,
      ops: [
        {
          op_id: "op-a-1",
          client_id: "phone-a",
          entity_type: "location",
          action: "upsert",
          created_at: 1000,
          payload_json: JSON.stringify({ id: "loc-a", name: "Garage A", kind: "home" }),
        },
      ],
    });

    const snapA = await stubA.getSnapshot();
    const snapB = await stubB.getSnapshot();
    expect(snapA.locations).toHaveLength(1);
    expect(snapB.locations).toHaveLength(0);
  });
});

describe("Gemini Decision 2 gym equipment scanner", () => {
  it("builds batched noul + choice questions including cardio and conditioning equipment", () => {
    const q = buildEquipmentDecisionQuestions();
    expect(Object.keys(q).length).toBe(CANONICAL_EQUIPMENT.length + 2);
    expect(q.has_dumbbell_pair?.type).toBe("noul");
    expect(q.has_ski_erg?.type).toBe("noul");
    expect(q.has_sled_turf?.type).toBe("noul");
    expect(q.has_resistance_bands?.type).toBe("noul");
    expect(q.dumbbell_max_tier?.type).toBe("choice");
    expect(q.gym_environment_class?.type).toBe("choice");
    if (q.gym_environment_class?.type === "choice") {
      expect(q.gym_environment_class.criteria.functional_conditioning).toBeDefined();
    }
    expect(CANONICAL_EQUIPMENT.find((e) => e.id === "sled_turf")?.category).toBe("cardio_conditioning");
  });

  it("routes calibrated probabilities into auto_added / verify / not_seen tiers and prefills dumbbell cap", async () => {
    const mockRunner: DecisionsRunner = {
      async create(params) {
        expect(params.model).toBe(DECISION_MODEL);
        expect(params.input.length).toBe(2); // instruction text + 1 image frame
        return {
          answers: {
            has_dumbbell_pair: { type: "noul", noul: 0.96, confidence: 0.96 },
            has_adjustable_bench: { type: "noul", noul: 0.91, confidence: 0.91 },
            has_resistance_bands: { type: "noul", noul: 0.62, confidence: 0.62 },
            has_ski_erg: { type: "noul", noul: 0.04, confidence: 0.96 },
            dumbbell_max_tier: {
              type: "choice",
              choice: "up_to_55lb",
              confidence: 0.78,
              probabilities: { up_to_55lb: 0.78, up_to_80lb: 0.16, uncertain: 0.06 },
            },
            gym_environment_class: {
              type: "choice",
              choice: "home_minimal",
              confidence: 0.93,
              probabilities: { home_minimal: 0.93, hotel_apartment: 0.05, commercial_full: 0.02 },
            },
          },
        };
      },
    };

    const result = await runGymEquipmentScan(
      [{ mime_type: "image/jpeg", data_base64: "ZmFrZQ==" }],
      mockRunner,
    );

    expect(result.auto_added.map((x) => x.equipment_id)).toEqual([
      "dumbbell_pair",
      "adjustable_bench",
    ]);
    expect(result.verify.map((x) => x.equipment_id)).toEqual(["resistance_bands"]);
    expect(result.dumbbell_cap?.estimated_max_per_hand_lb).toBe(55);
    expect(result.dumbbell_cap?.prefill).toBe(true);
    expect(result.environment_class?.choice).toBe("home_minimal");

    // Also verify HTTP route wiring through createWorkerHandler
    const handler = createWorkerHandler({ decisionsRunner: mockRunner });
    const httpRes = await handler.fetch(
      new Request("https://anyset.local/vision/scan", {
        method: "POST",
        headers: { "content-type": "application/json", ...AUTH },
        body: JSON.stringify({
          location_id: "loc-home",
          frames: [{ mime_type: "image/jpeg", data_base64: "ZmFrZQ==" }],
        }),
      }),
      { ...env, API_AUTH_TOKEN: "test-token" },
    );
    expect(httpRes.status).toBe(200);
    const httpBody = (await httpRes.json()) as { auto_added: Array<{ equipment_id: string }> };
    expect(httpBody.auto_added).toHaveLength(2);
  });
});
