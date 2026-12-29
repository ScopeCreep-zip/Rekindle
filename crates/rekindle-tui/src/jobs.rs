//! Every request this client makes beside the session's own changes. The app
//! never waits for one: its answer comes back as a [`Done`], which says what
//! it was for.

use std::sync::Arc;

use rekindle_client::ssh_agent::{self, AgentError};
use rekindle_client::{ClientError, DaemonClient, Ran};
use rekindle_ipc::protocol::{skin, IpcRequest};
use rekindle_types::dto::identity::IdentitySummary;
use rekindle_types::dto::skin_library::SkinApplied;
use rekindle_types::intent::{HeldReview, IntentProof, IntentReview};
use rekindle_types::subscription_events::ConversationRef;
use tokio::task::JoinSet;

use crate::overlay::page::{Contents, Page};
use crate::pane::composer::Asked;
use crate::store::fetch::{fetch, Arrived, Need};
use crate::store::InVoice;

/// What the answer to a request is for.
#[derive(Debug, Clone)]
pub enum After {
    /// Only a refusal is worth saying.
    Nothing,
    /// Say this when it worked.
    Say(&'static str),
    Draft(ConversationRef, Asked),
    /// The id of a new thread of this community, to open.
    Thread(String),
    /// A new post in a forum of this community, to open.
    Post(String),
    /// We are in a voice room now, or in none.
    Voice(Option<InVoice>),
    /// A session, to go to.
    Session,
    Unlock,
}

#[derive(Debug)]
pub enum Done {
    Fetched(Need, Result<Arrived, ClientError>),
    Answered {
        after: After,
        result: Result<Ran, ClientError>,
        /// The review that was committed, when it was one.
        review: Option<Box<IntentReview>>,
    },
    Page(Page, Result<Contents, ClientError>),
    Held(Vec<HeldReview>),
    Skin(Box<SkinApplied>),
    Identities(Vec<IdentitySummary>),
    /// The SSH agent opened nothing, and why when it should have.
    NoAgent(Option<AgentError>),
}

#[derive(Default)]
pub struct Jobs(JoinSet<Option<Done>>);

impl Jobs {
    pub fn ask(&mut self, client: &Arc<DaemonClient>, request: IpcRequest, after: After) {
        let client = Arc::clone(client);
        self.0.spawn(async move {
            Some(Done::Answered {
                after,
                result: client.request_outcome(request).await,
                review: None,
            })
        });
    }

    /// Do what `review` holds, with `proof`.
    pub fn commit(
        &mut self,
        client: &Arc<DaemonClient>,
        review: IntentReview,
        proof: IntentProof,
        after: After,
    ) {
        let client = Arc::clone(client);
        self.0.spawn(async move {
            Some(Done::Answered {
                after,
                result: client.commit_intent(review.intent_id, proof).await,
                review: Some(Box::new(review)),
            })
        });
    }

    pub fn fetch(&mut self, client: &Arc<DaemonClient>, need: Need) {
        let client = Arc::clone(client);
        self.0.spawn(async move {
            let answer = fetch(&client, need.clone()).await;
            Some(Done::Fetched(need, answer))
        });
    }

    pub fn page(&mut self, client: &Arc<DaemonClient>, page: Page) {
        let client = Arc::clone(client);
        self.0.spawn(async move {
            let contents = page.load(&client).await;
            Some(Done::Page(page, contents))
        });
    }

    /// The reviews the Host holds for this identity.
    pub fn held(&mut self, client: &Arc<DaemonClient>) {
        self.quietly(client, IpcRequest::IntentListHeld, Done::Held);
    }

    pub fn skin(&mut self, client: &Arc<DaemonClient>) {
        self.quietly(client, IpcRequest::from(skin::Get { id: None }), Done::Skin);
    }

    pub fn identities(&mut self, client: &Arc<DaemonClient>) {
        self.quietly(
            client,
            IpcRequest::from(rekindle_ipc::protocol::identity::List),
            Done::Identities,
        );
    }

    /// Open the first of `identities` that the user's SSH agent has a key to.
    pub fn agent(&mut self, client: &Arc<DaemonClient>, identities: &[IdentitySummary]) {
        let client = Arc::clone(client);
        let keys = identities
            .iter()
            .map(|identity| identity.public_key.clone());
        let keys: Vec<String> = keys.collect();
        self.0.spawn(async move {
            for identity in keys {
                match ssh_agent::proof(&client, &identity).await {
                    Ok(None) => {}
                    Ok(Some(proof)) => {
                        let unlock = IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
                            identity,
                            proof,
                        });
                        return Some(Done::Answered {
                            after: After::Unlock,
                            result: client.request_outcome(unlock).await,
                            review: None,
                        });
                    }
                    Err(why) => return Some(Done::NoAgent(Some(why))),
                }
            }
            Some(Done::NoAgent(None))
        });
    }

    /// Ask for something whose absence the user need not be told of.
    fn quietly<T: serde::de::DeserializeOwned + Send + 'static>(
        &mut self,
        client: &Arc<DaemonClient>,
        request: IpcRequest,
        done: fn(T) -> Done,
    ) {
        let client = Arc::clone(client);
        let name = request.name();
        self.0.spawn(async move {
            match client.ask_as(request).await {
                Ok(answer) => Some(done(answer)),
                Err(_) => {
                    tracing::warn!(request = name, "not answered");
                    None
                }
            }
        });
    }

    /// The next answer; waits forever when nothing was asked. Dropping this
    /// future loses nothing.
    pub async fn next(&mut self) -> Done {
        loop {
            match self.0.join_next().await {
                Some(Ok(Some(done))) => return done,
                Some(Ok(None)) => {}
                Some(Err(e)) if e.is_cancelled() => {}
                Some(Err(e)) => std::panic::resume_unwind(e.into_panic()),
                None => std::future::pending().await,
            }
        }
    }

    /// Forget every request: its answer belongs to what is no longer shown.
    pub fn clear(&mut self) {
        self.0.abort_all();
    }
}
