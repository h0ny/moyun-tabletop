use serde::{Deserialize, Serialize};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

#[derive(Debug, Default)]
pub struct JunqiGame;
impl JunqiGame {
    pub fn new() -> Self { Self }
}

#[derive(Debug, Deserialize)]
pub struct JunqiAction;
#[derive(Debug, Serialize)]
pub struct JunqiView;

impl Game for JunqiGame {
    type Action = JunqiAction;
    type View = JunqiView;
    fn apply(&mut self, _: Seat, _: Self::Action) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_disconnect_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn view(&self, _: Viewer) -> Self::View { JunqiView }
    fn phase(&self) -> Phase { Phase::Setup }
    fn current_turn(&self) -> Option<Seat> { None }
    fn outcome(&self) -> Option<GameOutcome> { None }
}
