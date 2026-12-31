//! An SSH agent of the test's own, whose key opens an identity.

use rekindle_client::ssh_agent::SshAgent;
use rekindle_ipc::protocol::{factor, read, IpcRequest, IpcResponse};
use rekindle_ipc::{Caller, HostApi as _};
use rekindle_node::host::Host;
use rekindle_types::intent::IntentProof;

/// OpenSSH's own agent, holding one new key.
pub(super) struct Agent {
    process: std::process::Child,
    pub(super) socket: std::path::PathBuf,
}

impl Agent {
    pub(super) fn start(dir: &std::path::Path) -> Self {
        let (socket, key) = (dir.join("agent"), dir.join("key"));
        let process = std::process::Command::new("ssh-agent")
            .arg("-D")
            .arg("-a")
            .arg(&socket)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("ssh-agent runs");
        let agent = Self { process, socket };
        let run = |program: &mut std::process::Command| {
            let ran = program.output().expect("it runs");
            assert!(ran.status.success(), "{ran:?}");
        };
        let made = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .output();
        assert!(made.expect("ssh-keygen runs").status.success());
        while !agent.socket.exists() {
            std::thread::yield_now();
        }
        run(std::process::Command::new("ssh-add")
            .arg(&key)
            .env("SSH_AUTH_SOCK", &agent.socket));
        agent
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Enrol the agent's key for `identity`, as `identity ssh enroll` does.
pub(super) async fn enrol(host: &Host, identity: &str, agent: &std::path::Path) {
    let query = factor::Query {
        identity: identity.to_owned(),
    };
    let answer = host.call(Caller::shell(), query.into()).await;
    let factors = read::<factor::Query>(answer).expect("the factors are told");
    let mut agent = SshAgent::at(agent).await.expect("an agent");
    let keys = agent.keys().await.expect("its keys");
    let request = agent.enrol(&keys[0], &factors).await.expect("a signature");
    let held = host.call(Caller::shell(), request.into()).await;
    let IpcResponse::IntentRequired(review) = held else {
        panic!("it is protected");
    };
    let passphrase = rekindle_test_fixtures::PASSPHRASE.to_owned().into();
    let commit = IpcRequest::IntentCommit {
        intent_id: review.intent_id,
        proof: IntentProof::Passphrase(passphrase),
    };
    let done = host.call(Caller::shell(), commit).await;
    assert!(matches!(done, IpcResponse::Ok { .. }), "{done:?}");
}
