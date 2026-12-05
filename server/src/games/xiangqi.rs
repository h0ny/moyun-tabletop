use serde::{Deserialize, Serialize};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

#[derive(Debug, Default)]
pub struct XiangqiGame;
impl XiangqiGame {
    pub fn new() -> Self { Self }
}

#[derive(Debug, Deserialize)]
pub struct XiangqiAction;
#[derive(Debug, Serialize)]
pub struct XiangqiView;

impl Game for XiangqiGame {
    type Action = XiangqiAction;
    type View = XiangqiView;
    fn apply(&mut self, _: Seat, _: Self::Action) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_disconnect_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn view(&self, _: Viewer) -> Self::View { XiangqiView }
    fn phase(&self) -> Phase { Phase::Playing }
    fn current_turn(&self) -> Option<Seat> { Some(0) }
    fn outcome(&self) -> Option<GameOutcome> { None }
}
