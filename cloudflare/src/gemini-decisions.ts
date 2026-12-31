import { GoogleGenAI } from "@google/genai";
import type {
  ConfidenceTier,
  DumbbellCapEstimate,
  EquipmentDetection,
  ScanFrameInput,
  VisionScanResponse,
} from "./schema";

export const DECISION_MODEL = "gemini-decision-2";

export interface CanonicalEquipmentItem {
  id: string;
  label: string;
  category: EquipmentDetection["category"];
  prompt: string;
}

/**
 * Canonical gym equipment taxonomy evaluated in a single zero-output-token
 * Gemini Decision 2 pass, covering strength, hypertrophy, cardio, and plyometrics gear.
 */
export const CANONICAL_EQUIPMENT: readonly CanonicalEquipmentItem[] = [
  // Free weights
  { id: "dumbbell_pair", label: "Dumbbells", category: "free_weights", prompt: "Are dumbbells (a fixed rack or adjustable pairs like PowerBlock/Bowflex/Nuobell) visible?" },
  { id: "olympic_barbell", label: "Olympic Barbell", category: "free_weights", prompt: "Is a straight Olympic barbell or standard barbell with weight plates visible?" },
  { id: "ez_curl_bar", label: "EZ Curl Bar", category: "free_weights", prompt: "Is a cambered/zig-zag EZ curl bar visible?" },
  { id: "trap_bar", label: "Trap / Hex Bar", category: "free_weights", prompt: "Is a hexagonal trap bar / deadlift hex bar visible?" },
  { id: "kettlebells", label: "Kettlebells", category: "free_weights", prompt: "Are one or more kettlebells visible?" },

  // Racks & benches
  { id: "adjustable_bench", label: "Adjustable Bench", category: "racks_benches", prompt: "Is an adjustable incline/decline weight bench clearly visible?" },
  { id: "flat_bench", label: "Flat Bench", category: "racks_benches", prompt: "Is a dedicated flat weight bench (or barbell bench press station) visible?" },
  { id: "power_rack", label: "Power Rack / Squat Stand", category: "racks_benches", prompt: "Is a squat rack, half rack, squat stand, or full power cage visible?" },
  { id: "smith_machine", label: "Smith Machine", category: "racks_benches", prompt: "Is a Smith machine (guided vertical barbell rails) visible?" },
  { id: "pullup_bar", label: "Pull-Up Bar", category: "racks_benches", prompt: "Is a pull-up bar (standalone, wall-mounted, or integrated on top of a rack/cable frame) visible?" },
  { id: "dip_station", label: "Dip Station", category: "racks_benches", prompt: "Are parallel dip bars or a dip station attachment visible?" },
  { id: "preacher_bench", label: "Preacher Curl Bench", category: "racks_benches", prompt: "Is a preacher curl bench or arm-blaster curl pad visible?" },
  { id: "back_extension", label: "Back Extension / Roman Chair", category: "racks_benches", prompt: "Is a 45-degree back extension bench, Roman chair, or GHD visible?" },

  // Cables & machines
  { id: "cable_stack", label: "Cable Stack / Functional Trainer", category: "cables_machines", prompt: "Is a cable pulley column, functional trainer, or cable crossover machine visible?" },
  { id: "lat_pulldown", label: "Lat Pulldown Machine", category: "cables_machines", prompt: "Is a dedicated lat pulldown station with thigh pads visible?" },
  { id: "seated_cable_row", label: "Seated Row Machine", category: "cables_machines", prompt: "Is a seated cable row or chest-supported row machine visible?" },
  { id: "leg_press", label: "Leg Press", category: "cables_machines", prompt: "Is a 45-degree or horizontal leg press machine visible?" },
  { id: "hack_squat", label: "Hack Squat", category: "cables_machines", prompt: "Is a hack squat or pendulum squat machine visible?" },
  { id: "leg_extension", label: "Leg Extension", category: "cables_machines", prompt: "Is a seated leg extension machine visible?" },
  { id: "leg_curl", label: "Leg Curl", category: "cables_machines", prompt: "Is a seated or lying hamstring leg curl machine visible?" },
  { id: "chest_press_machine", label: "Chest Press Machine", category: "cables_machines", prompt: "Is a selectorized or plate-loaded chest press machine visible?" },
  { id: "pec_deck", label: "Pec Deck / Rear Delt Fly", category: "cables_machines", prompt: "Is a pec deck / chest fly / reverse fly machine visible?" },
  { id: "calf_raise_machine", label: "Calf Raise Machine", category: "cables_machines", prompt: "Is a standing or seated calf raise machine visible?" },

  // Cardio / Conditioning / Plyo
  { id: "sled_turf", label: "Sled + Turf", category: "cardio_conditioning", prompt: "Is a push/pull prowler sled or indoor sprint turf visible?" },
  { id: "ski_erg", label: "SkiErg", category: "cardio_conditioning", prompt: "Is a Concept2 SkiErg or vertical ski ergometer visible?" },
  { id: "rower", label: "RowErg / Rower", category: "cardio_conditioning", prompt: "Is an indoor rowing machine (such as a Concept2 RowErg) visible?" },
  { id: "air_bike", label: "Air / Assault Bike", category: "cardio_conditioning", prompt: "Is a fan-resistance air bike (Assault Bike, Echo Bike) visible?" },
  { id: "treadmill", label: "Treadmill", category: "cardio_conditioning", prompt: "Is a motorized or curved manual treadmill visible?" },
  { id: "wall_ball", label: "Wall Balls / Med Balls", category: "cardio_conditioning", prompt: "Are soft wall balls or medicine balls visible?" },
  { id: "sandbag", label: "Sandbag", category: "cardio_conditioning", prompt: "Is a heavy training sandbag with handles visible?" },
  { id: "plyo_box", label: "Plyo Box", category: "cardio_conditioning", prompt: "Is a wooden, foam, or steel plyometric jump box visible?" },

  // Bands & accessories
  { id: "resistance_bands", label: "Resistance Bands", category: "bands_accessories", prompt: "Are pull-up loop resistance bands or tube bands visible?" },
  { id: "suspension_trainer", label: "Suspension Trainer (TRX)", category: "bands_accessories", prompt: "Are suspension trainer straps (TRX or gymnastic rings) visible?" },
  { id: "landmine", label: "Landmine Attachment", category: "bands_accessories", prompt: "Is a barbell landmine pivot sleeve attachment visible?" },
] as const;

const DUMBBELL_TIER_TO_LB: Record<string, number | null> = {
  none: null,
  up_to_30lb: 30,
  up_to_55lb: 55,
  up_to_80lb: 80,
  over_80lb: 100,
  uncertain: null,
};

export interface DecisionAnswerShape {
  type: "noul" | "choice" | "score";
  noul?: number;
  choice?: string;
  confidence: number;
  probabilities?: Record<string, number>;
}

export interface DecisionsRunner {
  create(params: {
    model: string;
    input: Array<{ type: "image"; data: string; mime_type: string } | { type: "text"; text: string }>;
    questions: Record<
      string,
      | { type: "noul"; instructions: string }
      | { type: "choice"; instructions: string; criteria: Record<string, string> }
    >;
  }): Promise<{ answers?: Record<string, DecisionAnswerShape> }>;
}

export function buildEquipmentDecisionQuestions(): Record<
  string,
  | { type: "noul"; instructions: string }
  | { type: "choice"; instructions: string; criteria: Record<string, string> }
> {
  const questions: Record<
    string,
    | { type: "noul"; instructions: string }
    | { type: "choice"; instructions: string; criteria: Record<string, string> }
  > = {};

  for (const item of CANONICAL_EQUIPMENT) {
    questions[`has_${item.id}`] = {
      type: "noul",
      instructions: item.prompt,
    };
  }

  questions.dumbbell_max_tier = {
    type: "choice",
    instructions:
      "If dumbbells are visible, estimate the heaviest single dumbbell weight based on the rack span, visible numbers, or adjustable dial type.",
    criteria: {
      none: "No dumbbells are visible in any frame.",
      up_to_30lb: "Light rack or compact pair maxing out around 25-30 lb per hand.",
      up_to_55lb: "Home adjustable pair (e.g. PowerBlock/Bowflex/Nuobell) or short rack maxing around 50-55 lb per hand.",
      up_to_80lb: "Medium dumbbell rack or heavy adjustable set maxing around 75-80 lb per hand.",
      over_80lb: "Full commercial dumbbell run reaching 90-100+ lb per hand.",
      uncertain: "Dumbbells are visible but maximum weight cannot be reliably estimated.",
    },
  };

  questions.gym_environment_class = {
    type: "choice",
    instructions: "Classify the overall gym environment shown across the frames.",
    criteria: {
      home_minimal: "Home, garage, or basement gym with compact free weights or single rack.",
      hotel_apartment: "Hotel or apartment fitness center with light dumbbells and 1-2 multi-gyms.",
      commercial_full: "Commercial strength/hypertrophy gym with multiple racks, machines, and full dumbbell run.",
      functional_conditioning: "Functional fitness / conditioning gym with turf, sleds, ergs, plyo boxes, and rigs.",
    },
  };

  return questions;
}

export function classifyProbability(p: number): ConfidenceTier {
  if (p >= 0.85) return "auto_added";
  if (p >= 0.35) return "verify";
  return "not_seen";
}

export function createGeminiDecisionsRunner(apiKey: string): DecisionsRunner {
  const ai = new GoogleGenAI({ apiKey, httpOptions: { apiVersion: "v1beta" } });
  return {
    async create(params) {
      const response = await ai.decisions.create(params as never);
      return {
        answers: response.answers as Record<string, DecisionAnswerShape> | undefined,
      };
    },
  };
}

export async function runGymEquipmentScan(
  frames: ScanFrameInput[],
  runner: DecisionsRunner,
): Promise<VisionScanResponse> {
  if (frames.length === 0) {
    throw new Error("At least one image frame is required.");
  }
  if (frames.length > 10) {
    throw new Error("At most 10 keyframes may be submitted per scan.");
  }

  const startedAt = Date.now();
  const input: Array<
    { type: "image"; data: string; mime_type: string } | { type: "text"; text: string }
  > = [
    {
      type: "text",
      text: "These images show a single gym or home workout space captured for equipment inventory mapping.",
    },
    ...frames.map((frame) => ({
      type: "image" as const,
      data: frame.data_base64,
      mime_type: frame.mime_type,
    })),
  ];

  const response = await runner.create({
    model: DECISION_MODEL,
    input,
    questions: buildEquipmentDecisionQuestions(),
  });

  const answers = response.answers ?? {};
  const auto_added: EquipmentDetection[] = [];
  const verify: EquipmentDetection[] = [];
  const not_seen: EquipmentDetection[] = [];

  for (const item of CANONICAL_EQUIPMENT) {
    const ans = answers[`has_${item.id}`];
    const probability = ans?.type === "noul" && typeof ans.noul === "number" ? ans.noul : 0;
    const confidence = typeof ans?.confidence === "number" ? ans.confidence : 0;
    const tier = classifyProbability(probability);
    const detection: EquipmentDetection = {
      equipment_id: item.id,
      label: item.label,
      category: item.category,
      probability,
      confidence,
      tier,
    };
    if (tier === "auto_added") auto_added.push(detection);
    else if (tier === "verify") verify.push(detection);
    else not_seen.push(detection);
  }

  auto_added.sort((a, b) => b.probability - a.probability);
  verify.sort((a, b) => b.probability - a.probability);

  const dbAns = answers.dumbbell_max_tier;
  let dumbbell_cap: DumbbellCapEstimate | null = null;
  if (dbAns?.type === "choice" && dbAns.choice) {
    const estimated = DUMBBELL_TIER_TO_LB[dbAns.choice] ?? null;
    dumbbell_cap = {
      tier_id: dbAns.choice,
      estimated_max_per_hand_lb: estimated,
      confidence: dbAns.confidence,
      prefill: estimated !== null && dbAns.confidence >= 0.6,
      probabilities: dbAns.probabilities ?? {},
    };
  }

  const envAns = answers.gym_environment_class;
  const environment_class =
    envAns?.type === "choice" && envAns.choice
      ? {
          choice: envAns.choice,
          confidence: envAns.confidence,
          probabilities: envAns.probabilities ?? {},
        }
      : null;

  return {
    model: DECISION_MODEL,
    latency_ms: Date.now() - startedAt,
    frame_count: frames.length,
    environment_class,
    dumbbell_cap,
    auto_added,
    verify,
    not_seen,
  };
}
