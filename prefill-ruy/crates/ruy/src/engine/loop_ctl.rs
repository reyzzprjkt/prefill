use tokio::sync::mpsc;

use crate::engine::AgentEngine;
use crate::engine::compaction;
use crate::engine::state::{AgentEvent, UserCommand};
use crate::provider::Provider;
use crate::tools::tool_definitions_for;

impl AgentEngine {
    /// Long-lived command loop serving interactive frontends (e.g. Phase 2 TUI).
    pub async fn run_loop(
        &mut self,
        mut cmd_rx: mpsc::Receiver<UserCommand>,
        event_tx: mpsc::Sender<AgentEvent>,
    ) {
        loop {
            let next = match self.deferred_cmds.pop_front() {
                Some(cmd) => cmd,
                None => match cmd_rx.recv().await {
                    Some(cmd) => cmd,
                    None => break,
                },
            };
            match next {
                UserCommand::Prompt(text) | UserCommand::Steer(text) => {
                    let _ = self
                        .run_prompt_with_commands(&text, Some(&mut cmd_rx), &event_tx)
                        .await;
                }
                UserCommand::Clear => self.messages.clear(),
                UserCommand::SetConfig(cfg) => match Provider::from_config(&cfg) {
                    Ok(p) => self.provider = Some(p),
                    Err(err) => {
                        let _ = event_tx.send(AgentEvent::Error(err.to_string())).await;
                    }
                },
                UserCommand::SetWebSearch(web) => {
                    self.tools.set_web_search(web);
                    self.tool_defs = tool_definitions_for(self.tools.has_web_search());
                }
                UserCommand::SetReasoning(effort) => self.config.reasoning = effort,
                UserCommand::Compact => {
                    if let Some((before_tokens, after_tokens)) =
                        compaction::compact_if_needed(&mut self.messages, 1)
                    {
                        let _ = event_tx
                            .send(AgentEvent::Compacted {
                                before_tokens,
                                after_tokens,
                            })
                            .await;
                    }
                }
                UserCommand::Approve { .. } | UserCommand::Deny { .. } | UserCommand::Cancel => {}
            }
        }
    }
}
