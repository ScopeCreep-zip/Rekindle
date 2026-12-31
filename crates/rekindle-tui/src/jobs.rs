//! Every request this client makes beside the session's own changes. The app
//! never waits for one: its answer comes back as a [`Done`], which says what
//! it was for.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use rekindle_client::ssh_agent::{self, AgentError};
use rekindle_client::{ClientError, DaemonClient, Ran};
use rekindle_ipc::protocol::{skin, CommunityRequest, IpcRequest, PinRequest};
use rekindle_types::dto::identity::IdentitySummary;
use rekindle_types::dto::skin_library::SkinApplied;
use rekindle_types::intent::{HeldReview, IntentProof, IntentReview};
use rekindle_types::subscription_events::ConversationRef;
use tokio::task::{Id, JoinSet};

use crate::content::picture::{Picture, MOST_BYTES};
use crate::overlay::page::{Contents, Page};
use crate::pane::composer::Asked;
use crate::store::fetch::{fetch, Arrived, Need};
use crate::store::pictures::Want;
use crate::store::InVoice;
use crate::words::message;

/// What the answer to a request is for.
#[derive(Debug, Clone)]
pub enum After {
    /// A submitted form remains owned by its originating tab until answered.
    Submitted {
        prompt: u64,
        next: Box<After>,
    },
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
    /// An address the Host let through, to hand to the browser.
    Link,
    /// The messages a search found, to choose from.
    Found,
    /// A community invite, whose link is copied.
    Invite,
    /// The id of a new group, to open.
    Group,
    /// A newly created community, to open.
    Community,
    /// A joined community, including publication still in progress.
    Joined,
    Unlock,
}

#[derive(Debug)]
pub enum Done {
    Restarted(Result<rekindle_client::spawn::Started, ClientError>),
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
    /// The system's opener was handed this address, and whether it took it.
    Opened {
        address: String,
        taken: bool,
    },
    /// A request broke off with no answer.
    Broke(Lost),
    /// The picture of an attachment, or why it is not shown.
    Picture {
        attachment: String,
        picture: Result<Box<Picture>, String>,
    },
}

/// What a request that broke off with no answer was for. Whoever waits on
/// it stops waiting.
#[derive(Debug, Clone)]
pub enum Lost {
    Fetch(Need),
    /// Something was asked of the Host. Whether it was done is not known.
    Asked(After),
    Page(Page),
    /// The picture of this attachment.
    Picture(String),
    /// Nothing waits on it.
    Quiet,
}

#[derive(Default)]
pub struct Jobs {
    running: JoinSet<Option<Done>>,
    restarting: JoinSet<Result<rekindle_client::spawn::Started, ClientError>>,
    pub restart_report: Option<String>,
    /// What each running request is for, until it answers.
    lost: HashMap<Id, Lost>,
}

impl Jobs {
    /// Work whose result the client has not handled yet.
    pub fn is_working(&self) -> bool {
        !self.running.is_empty() || self.is_restarting()
    }

    pub fn is_restarting(&self) -> bool {
        !self.restarting.is_empty()
    }

    pub fn restart(&mut self) {
        if self.is_restarting() {
            return;
        }
        self.restart_report = Some(crate::words::service::RESTARTING.to_owned());
        self.restarting.spawn(async {
            let opts = rekindle_client::spawn::SpawnOpts::beside_current_exe()?;
            rekindle_client::spawn::restart(&opts).await
        });
    }

    fn spawn(&mut self, lost: Lost, work: impl Future<Output = Option<Done>> + Send + 'static) {
        let id = self.running.spawn(work).id();
        self.lost.insert(id, lost);
    }

    pub fn ask(&mut self, client: &Arc<DaemonClient>, request: IpcRequest, after: After) {
        let client = Arc::clone(client);
        self.spawn(Lost::Asked(after.clone()), async move {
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
        self.spawn(Lost::Asked(after.clone()), async move {
            Some(Done::Answered {
                after,
                result: client.commit_intent(review.intent_id, proof).await,
                review: Some(Box::new(review)),
            })
        });
    }

    pub fn fetch(&mut self, client: &Arc<DaemonClient>, need: Need) {
        let client = Arc::clone(client);
        self.spawn(Lost::Fetch(need.clone()), async move {
            let answer = fetch(&client, need.clone()).await;
            Some(Done::Fetched(need, answer))
        });
    }

    pub fn page(&mut self, client: &Arc<DaemonClient>, page: Page) {
        let client = Arc::clone(client);
        self.spawn(Lost::Page(page.clone()), async move {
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
        self.spawn(Lost::Asked(After::Unlock), async move {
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

    /// Hand `address` to the program the system opens addresses with. It
    /// is one argument of that program and passes through no shell. The
    /// program gets none of this terminal: what it printed would land on
    /// the screen.
    pub fn open(&mut self, address: String) {
        let opening = self.running.spawn_blocking(move || {
            let (program, before): (&str, &[&str]) = if cfg!(target_os = "macos") {
                ("open", &[])
            } else if cfg!(windows) {
                ("rundll32", &["url.dll,FileProtocolHandler"])
            } else {
                ("xdg-open", &[])
            };
            let status = std::process::Command::new(program)
                .env_remove("OSC7577_TOKEN")
                .args(before)
                .arg(&address)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
            let taken = status.is_ok_and(|status| status.success());
            Some(Done::Opened { address, taken })
        });
        self.lost.insert(opening.id(), Lost::Quiet);
    }

    /// Read and decode the picture `want` names, where the Host says the
    /// file was saved. The file is the user's own; nothing is fetched. The
    /// decoding is work for a thread of its own.
    pub fn picture(&mut self, client: &Arc<DaemonClient>, want: Want, ground: [u8; 3]) {
        /// The one field of an attachment's record that is used.
        #[derive(serde::Deserialize)]
        struct Record {
            #[serde(default, alias = "localPath")]
            local_path: Option<String>,
        }
        let client = Arc::clone(client);
        let attachment = want.attachment.clone();
        self.spawn(Lost::Picture(attachment.clone()), async move {
            let request = PinRequest::AttachmentInfo {
                community: want.community,
                channel_id: want.channel,
                attachment_id: want.attachment,
            };
            let request = IpcRequest::Community(CommunityRequest::Pins(request));
            let record: Result<Option<Record>, _> = client.ask_as(request).await;
            let path = record.ok().flatten().and_then(|record| record.local_path);
            let picture = match path {
                None => Err(message::PICTURE_NOT_HERE.to_owned()),
                Some(path) => {
                    let (kind, room) = (want.kind, want.room);
                    let decoded = tokio::task::spawn_blocking(move || {
                        let size = std::fs::metadata(&path).map(|file| file.len());
                        match size {
                            Err(_) => Err(message::PICTURE_NOT_HERE),
                            Ok(size) if size > MOST_BYTES => Err(message::PICTURE_TOO_LARGE),
                            Ok(_) => std::fs::read(&path)
                                .map_err(|_| message::PICTURE_NOT_HERE)
                                .and_then(|bytes| {
                                    Picture::decode(&bytes, kind, room, ground)
                                        .map_err(|_| message::PICTURE_UNREADABLE)
                                }),
                        }
                    });
                    match decoded.await {
                        Ok(picture) => picture.map_err(str::to_owned),
                        Err(_) => Err(message::PICTURE_UNREADABLE.to_owned()),
                    }
                }
            };
            Some(Done::Picture {
                attachment,
                picture: picture.map(Box::new),
            })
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
        self.spawn(Lost::Quiet, async move {
            if let Ok(answer) = client.ask_as(request).await {
                Some(done(answer))
            } else {
                tracing::warn!(request = name, "not answered");
                None
            }
        });
    }

    /// The next answer; waits forever when nothing was asked. Dropping this
    /// future loses nothing. A request that panicked answers
    /// [`Done::Broke`] with what it was for; one that was forgotten answers
    /// nothing.
    pub async fn next(&mut self) -> Done {
        loop {
            let completed = tokio::select! {
                restarted = self.restarting.join_next(), if !self.restarting.is_empty() => {
                    let result = match restarted {
                        Some(Ok(result)) => result,
                        Some(Err(_)) | None => Err(ClientError::Spawn(
                            "restart interrupted; check Connection and try again".into(),
                        )),
                    };
                    return Done::Restarted(result);
                }
                completed = self.running.join_next_with_id(), if !self.running.is_empty() => completed,
                else => return std::future::pending().await,
            };
            match completed {
                Some(Ok((id, done))) => {
                    self.lost.remove(&id);
                    if let Some(done) = done {
                        return done;
                    }
                }
                Some(Err(broke)) => {
                    let lost = self.lost.remove(&broke.id());
                    if broke.is_cancelled() {
                        continue;
                    }
                    tracing::warn!("a request broke off");
                    match lost {
                        Some(Lost::Quiet) | None => {}
                        Some(
                            lost @ (Lost::Fetch(_)
                            | Lost::Asked(_)
                            | Lost::Page(_)
                            | Lost::Picture(_)),
                        ) => {
                            return Done::Broke(lost);
                        }
                    }
                }
                None => std::future::pending().await,
            }
        }
    }

    /// Forget every request: its answer belongs to what is no longer shown.
    pub fn clear(&mut self) {
        self.running.abort_all();
    }
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
