use serde::{Deserialize, Serialize};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

#[derive(Debug, Default)]
pub struct GomokuGame;
impl GomokuGame {
    pub fn new() -> Self { Self }
}

#[derive(Debug, Deserialize)]
pub struct GomokuAction;
#[derive(Debug, Serialize)]
pub struct GomokuView;

impl Game for GomokuGame {
    type Action = GomokuAction;
    type View = GomokuView;
    fn apply(&mut self, _: Seat, _: Self::Action) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_disconnect_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn view(&self, _: Viewer) -> Self::View { GomokuView }
    fn phase(&self) -> Phase { Phase::Playing }
    fn current_turn(&self) -> Option<Seat> { Some(0) }
    fn outcome(&self) -> Option<GameOutcome> { None }
}
