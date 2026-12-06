use std::time::Instant;

use crate::games::{Phase, Seat, TimerConfig};
use crate::protocol::ClockSnapshot;

#[derive(Debug, Clone)]
pub struct RoomClock {
    config: TimerConfig,
    num_seats: usize,
    bank_remaining_ms: Vec<Option<u64>>,
    turn_remaining_ms: Vec<Option<u64>>,
    timeout_reported: Vec<bool>,
    paused: bool,
    last_phase: Option<Phase>,
    last_active_seats: Vec<Seat>,
    last_tick: Instant,
}

impl RoomClock {
    pub fn new(config: TimerConfig, num_seats: usize) -> Self {
        let bank_ms = config.total_secs.map(|secs| u64::from(secs) * 1000);
        Self {
            config,
            num_seats,
            bank_remaining_ms: vec![bank_ms; num_seats],
            turn_remaining_ms: vec![None; num_seats],
            timeout_reported: vec![false; num_seats],
            paused: true,
            last_phase: None,
            last_active_seats: Vec::new(),
            last_tick: Instant::now(),
        }
    }

    pub fn reset(&mut self) {
        let bank_ms = self.config.total_secs.map(|secs| u64::from(secs) * 1000);
        self.bank_remaining_ms = vec![bank_ms; self.num_seats];
        self.turn_remaining_ms = vec![None; self.num_seats];
        self.timeout_reported = vec![false; self.num_seats];
        self.paused = true;
        self.last_phase = None;
        self.last_active_seats.clear();
        self.last_tick = Instant::now();
    }

    pub fn start_for_game(&mut self, phase: Phase, active_seats: &[Seat]) {
        self.reset();
        self.paused = phase == Phase::Finished;
        self.last_phase = Some(phase);
        self.last_active_seats = active_seats.to_vec();
        self.last_tick = Instant::now();

        let initial_turn_ms = match phase {
            Phase::Setup => self
                .config
                .setup_secs
                .or(self.config.per_move_secs)
                .map(|s| u64::from(s) * 1000),
            Phase::Playing => self.config.per_move_secs.map(|s| u64::from(s) * 1000),
            Phase::Finished => None,
        };

        for &seat in active_seats {
            if seat < self.num_seats {
                self.turn_remaining_ms[seat] = initial_turn_ms;
            }
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        if !self.paused && paused {
            self.flush_elapsed();
        } else if self.paused && !paused {
            self.last_tick = Instant::now();
        }
        self.paused = paused;
    }

    /// Deducts elapsed wall time since `last_tick` from currently active seats so fast
    /// sequential actions (e.g. Junqi setup swaps faster than the 500ms tick) never freeze clocks.
    fn flush_elapsed(&mut self) {
        let now = Instant::now();
        let elapsed_ms = now.duration_since(self.last_tick).as_millis() as u64;
        self.last_tick = now;

        let Some(phase) = self.last_phase else {
            return;
        };
        if self.paused || phase == Phase::Finished || elapsed_ms == 0 {
            return;
        }

        let deduct_bank = phase == Phase::Playing || self.config.setup_secs.is_none();
        for &seat in &self.last_active_seats {
            if seat >= self.num_seats {
                continue;
            }
            if let Some(turn_ms) = self.turn_remaining_ms[seat].as_mut() {
                *turn_ms = turn_ms.saturating_sub(elapsed_ms);
            }
            if deduct_bank && let Some(bank_ms) = self.bank_remaining_ms[seat].as_mut() {
                *bank_ms = bank_ms.saturating_sub(elapsed_ms);
            }
        }
    }

    pub fn on_move_applied(
        &mut self,
        acting_seat: Seat,
        phase: Phase,
        active_seats: &[Seat],
        reset_actor_setup: bool,
    ) {
        self.flush_elapsed();
        let prev_phase = self.last_phase;
        let actor_was_active = self.last_active_seats.contains(&acting_seat);

        // Apply Fischer increment only when the acting seat was on the clock during play.
        if prev_phase == Some(Phase::Playing)
            && actor_was_active
            && acting_seat < self.num_seats
            && let (Some(inc_secs), Some(bank)) = (
                self.config.increment_secs,
                self.bank_remaining_ms[acting_seat].as_mut(),
            )
        {
            *bank = bank.saturating_add(u64::from(inc_secs) * 1000);
        }

        self.refresh_turn_timers(
            phase,
            active_seats,
            actor_was_active,
            false,
            if reset_actor_setup { Some(acting_seat) } else { None },
        );
    }

    pub fn on_timeout_applied(&mut self, phase: Phase, active_seats: &[Seat]) {
        self.flush_elapsed();
        self.refresh_turn_timers(phase, active_seats, true, true, None);
    }

    pub fn on_seat_eliminated(
        &mut self,
        eliminated_seat: Seat,
        phase: Phase,
        active_seats: &[Seat],
    ) {
        self.flush_elapsed();
        if eliminated_seat < self.num_seats {
            self.turn_remaining_ms[eliminated_seat] = None;
            self.bank_remaining_ms[eliminated_seat] = None;
            self.timeout_reported[eliminated_seat] = false;
        }
        let was_active = self.last_active_seats.contains(&eliminated_seat);
        self.refresh_turn_timers(phase, active_seats, was_active, false, None);
    }

    fn refresh_turn_timers(
        &mut self,
        phase: Phase,
        active_seats: &[Seat],
        reset_playing_active: bool,
        from_timeout: bool,
        reset_setup_seat: Option<Seat>,
    ) {
        let prev_phase = self.last_phase;
        let deduct_bank = phase == Phase::Playing || self.config.setup_secs.is_none();

        if phase == Phase::Finished {
            self.turn_remaining_ms.fill(None);
            self.timeout_reported.fill(false);
            self.paused = true;
            self.last_phase = Some(phase);
            self.last_active_seats.clear();
            self.last_tick = Instant::now();
            return;
        }

        // Clear timers for seats no longer active.
        for seat in 0..self.num_seats {
            if !active_seats.contains(&seat) {
                self.turn_remaining_ms[seat] = None;
                self.timeout_reported[seat] = false;
            }
        }

        match phase {
            Phase::Setup => {
                let setup_ms = self
                    .config
                    .setup_secs
                    .or(self.config.per_move_secs)
                    .map(|s| u64::from(s) * 1000);
                for &seat in active_seats {
                    if seat >= self.num_seats {
                        continue;
                    }
                    let newly_active = prev_phase != Some(Phase::Setup)
                        || !self.last_active_seats.contains(&seat)
                        || reset_setup_seat == Some(seat);
                    if newly_active {
                        self.turn_remaining_ms[seat] = setup_ms;
                        self.timeout_reported[seat] = false;
                    }
                }
            }
            Phase::Playing => {
                let move_ms = self.config.per_move_secs.map(|s| u64::from(s) * 1000);
                for &seat in active_seats {
                    if seat >= self.num_seats {
                        continue;
                    }
                    let was_active = self.last_active_seats.contains(&seat);
                    let should_reset = reset_playing_active
                        || prev_phase != Some(Phase::Playing)
                        || !was_active;
                    if should_reset {
                        self.turn_remaining_ms[seat] = move_ms;
                        let bank_exhausted =
                            deduct_bank && matches!(self.bank_remaining_ms[seat], Some(0));
                        let turn_exhausted = matches!(self.turn_remaining_ms[seat], Some(0));
                        if !was_active
                            || prev_phase != Some(Phase::Playing)
                            || !from_timeout
                            || (!turn_exhausted && !bank_exhausted)
                        {
                            self.timeout_reported[seat] = false;
                        }
                    }
                }
            }
            Phase::Finished => {}
        }

        self.last_phase = Some(phase);
        self.last_active_seats = active_seats.to_vec();
        self.last_tick = Instant::now();
    }

    /// Advances the clock by elapsed wall time and returns any seats whose timer expired.
    pub fn tick(&mut self, phase: Phase, active_seats: &[Seat]) -> Vec<Seat> {
        let now = Instant::now();
        let elapsed_ms = now.duration_since(self.last_tick).as_millis() as u64;
        self.last_tick = now;

        if self.paused || phase == Phase::Finished {
            return Vec::new();
        }

        let mut timed_out = Vec::new();
        let deduct_bank = phase == Phase::Playing || self.config.setup_secs.is_none();

        for &seat in active_seats {
            if seat >= self.num_seats {
                continue;
            }

            if elapsed_ms > 0 {
                if let Some(turn_ms) = self.turn_remaining_ms[seat].as_mut() {
                    *turn_ms = turn_ms.saturating_sub(elapsed_ms);
                }

                if deduct_bank && let Some(bank_ms) = self.bank_remaining_ms[seat].as_mut() {
                    *bank_ms = bank_ms.saturating_sub(elapsed_ms);
                }
            }

            let turn_zero = matches!(self.turn_remaining_ms[seat], Some(0));
            let bank_zero = deduct_bank && matches!(self.bank_remaining_ms[seat], Some(0));
            if (turn_zero || bank_zero) && !self.timeout_reported[seat] {
                self.timeout_reported[seat] = true;
                timed_out.push(seat);
            }
        }

        timed_out
    }

    pub fn snapshot(&self) -> ClockSnapshot {
        ClockSnapshot {
            config: self.config.clone(),
            bank_remaining_ms: self.bank_remaining_ms.clone(),
            turn_remaining_ms: self.turn_remaining_ms.clone(),
            paused: self.paused,
        }
    }

    #[cfg(test)]
    pub(super) fn force_turn_zero_for_test(&mut self, seat: Seat) {
        if seat < self.num_seats {
            self.turn_remaining_ms[seat] = Some(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_sibling_move_does_not_reset_expired_seat_timer() {
        let cfg = TimerConfig {
            per_move_secs: Some(30),
            total_secs: None,
            increment_secs: None,
            setup_secs: Some(60),
        };
        let mut clock = RoomClock::new(cfg, 2);
        clock.start_for_game(Phase::Setup, &[0, 1]);
        clock.turn_remaining_ms[1] = Some(0);

        // Seat 0 swaps setup pieces -> seat 1's expired 0ms timer must NOT be replenished!
        clock.on_move_applied(0, Phase::Setup, &[0, 1], false);
        assert_eq!(clock.turn_remaining_ms[1], Some(0));

        // Even with 0ms elapsed, tick catches seat 1 once (edge-triggered) without repeating.
        assert_eq!(clock.tick(Phase::Setup, &[0, 1]), vec![1]);
        assert!(clock.tick(Phase::Setup, &[0, 1]).is_empty());
    }
}
