use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;

use super::{ChatRequest, ChatResponse, StreamEvent, emit_events};
use crate::error::RuyError;

type ScriptedTurn = Result<(Vec<StreamEvent>, ChatResponse), RuyError>;

/// Deterministic scripted provider for unit tests (zero network calls).
#[derive(Debug, Clone)]
pub struct MockProvider {
    turns: Arc<Mutex<VecDeque<ScriptedTurn>>>,
}

impl MockProvider {
    pub fn new(turns: Vec<ScriptedTurn>) -> Self {
        Self {
            turns: Arc::new(Mutex::new(VecDeque::from(turns))),
        }
    }

    pub async fn stream_chat(
        &self,
        _req: &ChatRequest,
        tx: &mpsc::Sender<StreamEvent>,
    ) -> Result<ChatResponse, RuyError> {
        let next = self
            .turns
            .lock()
            .map_err(|_| RuyError::Provider("mock provider mutex poisoned".to_string()))?
            .pop_front();

        let (events, response) =
            next.ok_or_else(|| RuyError::Provider("mock provider exhausted".to_string()))??;

        emit_events(tx, events).await?;
        Ok(response)
    }
}
