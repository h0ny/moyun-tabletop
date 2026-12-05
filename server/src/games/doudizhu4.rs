use serde::{Deserialize, Serialize};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

#[derive(Debug, Default)]
pub struct Doudizhu4Game;
impl Doudizhu4Game {
    pub fn new() -> Self { Self }
}

#[derive(Debug, Deserialize)]
pub struct Doudizhu4Action;
#[derive(Debug, Serialize)]
pub struct Doudizhu4View;

impl Game for Doudizhu4Game {
    type Action = Doudizhu4Action;
    type View = Doudizhu4View;
    fn apply(&mut self, _: Seat, _: Self::Action) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_disconnect_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn view(&self, _: Viewer) -> Self::View { Doudizhu4View }
    fn phase(&self) -> Phase { Phase::Setup }
    fn current_turn(&self) -> Option<Seat> { Some(0) }
    fn outcome(&self) -> Option<GameOutcome> { None }
}
