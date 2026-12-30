use anyset_domain::ExecutionMode;
use rune::AppSpec;

use crate::view;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    ActiveSet,
    LongRest,
}

#[derive(Debug, Clone)]
pub struct State {
    pub phase: Phase,
    #[allow(dead_code)]
    pub mode: ExecutionMode,
    pub exercise_name: &'static str,
    pub current_set: u8,
    pub total_sets: u8,
    pub weight_per_hand_lb: u16,
    pub max_per_hand_lb: u16,
    pub step_lb: u16,
    pub reps: u16,
    pub target_reps_min: u16,
    pub target_reps_max: u16,
    pub rest_seconds: u16,
    pub show_cap_info: bool,
    pub last_logged: Option<(u16, u16)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            phase: Phase::ActiveSet,
            mode: ExecutionMode::Sequential,
            exercise_name: "DB Chest Press",
            current_set: 2,
            total_sets: 4,
            weight_per_hand_lb: 55,
            max_per_hand_lb: 55,
            step_lb: 5,
            reps: 16,
            target_reps_min: 15,
            target_reps_max: 17,
            rest_seconds: 120,
            show_cap_info: false,
            last_logged: Some((55, 16)),
        }
    }
}

impl State {
    pub fn dec_weight(&mut self) {
        self.weight_per_hand_lb = self.weight_per_hand_lb.saturating_sub(self.step_lb).max(5);
        self.show_cap_info = false;
    }

    pub fn inc_weight(&mut self) {
        if self.weight_per_hand_lb >= self.max_per_hand_lb {
            self.show_cap_info = !self.show_cap_info;
        } else {
            self.weight_per_hand_lb = (self.weight_per_hand_lb + self.step_lb).min(self.max_per_hand_lb);
        }
    }

    pub fn dec_reps(&mut self) {
        self.reps = self.reps.saturating_sub(1).max(1);
    }

    pub fn inc_reps(&mut self) {
        self.reps = (self.reps + 1).min(50);
    }

    pub fn log_set(&mut self) {
        self.last_logged = Some((self.weight_per_hand_lb, self.reps));
        self.show_cap_info = false;
        self.rest_seconds = 120;
        self.phase = Phase::LongRest;
    }

    pub fn skip_rest(&mut self) {
        self.phase = Phase::ActiveSet;
        if self.current_set < self.total_sets {
            self.current_set += 1;
        }
    }
}

pub fn start() {
    rune::run(AppSpec::<State> {
        scenes: &[("rest", |s| s.phase = Phase::LongRest)],
        ..AppSpec::new("Anyset", (412.0, 915.0), State::default, view::view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn field_instrument_cap_and_log_flow_works_headlessly() {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::default(), view::view, (412.0, 915.0), env);
        rt.frame(0.0);

        // Tapping MAX at the 55 lb Home Gym cap opens the cap explanation instead of exceeding 55.
        let (mx, my) = rt.find("weight_inc").expect("weight_inc keycap present");
        rt.pointer_down(mx, my);
        rt.pointer_up(mx, my);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.weight_per_hand_lb, 55);
        assert!(rt.state.show_cap_info);

        // Tapping LOG SET transitions into Signal Teal Long Rest.
        let (lx, ly) = rt.find("log_set").expect("log_set CTA present");
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.phase, Phase::LongRest);

        // Tapping SKIP REST advances to Set 3 of 4.
        let (sx, sy) = rt.find("skip_rest").expect("skip_rest CTA present");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.phase, Phase::ActiveSet);
        assert_eq!(rt.state.current_set, 3);
    }
}
