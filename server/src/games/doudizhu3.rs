use serde::{Deserialize, Serialize};
use crate::games::{Game, GameError, GameEvent, GameOutcome, Phase, Seat, Viewer};

#[derive(Debug, Default)]
pub struct Doudizhu3Game;
impl Doudizhu3Game {
    pub fn new() -> Self { Self }
}

#[derive(Debug, Deserialize)]
pub struct Doudizhu3Action;
#[derive(Debug, Serialize)]
pub struct Doudizhu3View;

impl Game for Doudizhu3Game {
    type Action = Doudizhu3Action;
    type View = Doudizhu3View;
    fn apply(&mut self, _: Seat, _: Self::Action) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn on_disconnect_timeout(&mut self, _: Seat) -> Result<Vec<GameEvent>, GameError> { Ok(vec![]) }
    fn view(&self, _: Viewer) -> Self::View { Doudizhu3View }
    fn phase(&self) -> Phase { Phase::Setup }
    fn current_turn(&self) -> Option<Seat> { Some(0) }
    fn outcome(&self) -> Option<GameOutcome> { None }
}
