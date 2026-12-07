//! SideChannel — a SOCK_SEQPACKET pair carrying file descriptors
//! (SCM_RIGHTS) beside a connection. Linux only.
//!
//! The fd-passing plane of shared-memory streaming: an arena's two memfds,
//! and DMA-BUF and fence fds. Every message is atomic (SEQPACKET keeps
//! message boundaries).
//!
//! # Order, not waiting
//!
//! The pair is non-blocking and nothing here waits on it. A descriptor is
//! always sent before the frame that announces it on the connection, so by
//! the time a receiver is told to expect one it is already queued:
//!
//! - the listener queues its arena's fds on the pair before it passes the
//!   dialler its end ([`offer_over_stream`]);
//! - an end queues its arena's fds before it sends the arena's ArenaSetup;
//! - a sender queues a DMA-BUF's fd before it sends its DmaBufRef.
//!
//! A receive that finds nothing is therefore a peer that broke the order
//! (`WouldBlock`), not a race.
//!
//! # Descriptors
//!
//! Every descriptor is an `OwnedFd` from the moment the kernel hands it
//! over, received close-on-exec. A message carrying other than the
//! descriptors its receiver expects is refused and all of them closed.

use std::io;
use std::os::unix::io::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};

#[derive(Debug)]
pub enum SideChannelError {
    CreateFailed(io::Error),
    SendFailed(io::Error),
    RecvFailed(io::Error),
    Closed,
    /// Nothing is queued: the peer announced a descriptor it had not sent.
    WouldBlock,
    /// The message is not the length its kind has.
    InvalidTag,
    UnexpectedTag(u8),
    /// The message carried other than the descriptors expected.
    WrongFdCount { expected: usize, actual: usize },
    /// The peer sent more control data than a message here carries; the
    /// kernel discarded the excess.
    ControlTruncated,
}

impl std::fmt::Display for SideChannelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CreateFailed(e) => write!(f, "socketpair failed: {e}"),
            Self::SendFailed(e) => write!(f, "sendmsg failed: {e}"),
            Self::RecvFailed(e) => write!(f, "recvmsg failed: {e}"),
            Self::Closed => write!(f, "peer closed"),
            Self::WouldBlock => write!(f, "no message queued"),
            Self::InvalidTag => write!(f, "invalid tag in received message"),
            Self::UnexpectedTag(t) => write!(f, "unexpected tag: 0x{t:02x}"),
            Self::WrongFdCount { expected, actual } => write!(f, "expected {expected} fds, got {actual}"),
            Self::ControlTruncated => write!(f, "control data truncated"),
        }
    }
}

impl std::error::Error for SideChannelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CreateFailed(e) | Self::SendFailed(e) | Self::RecvFailed(e) => Some(e),
            _ => None,
        }
    }
}

// ── One message, at most two descriptors ────────────────────────

/// The most descriptors one message carries (an arena's two memfds).
const MAX_FDS: usize = 2;

/// Room for one SCM_RIGHTS control message of `MAX_FDS` descriptors,
/// aligned as the kernel's `cmsghdr` requires.
#[repr(C, align(8))]
struct Control([u8; CONTROL_LEN]);

const CONTROL_LEN: usize = 24;
const _: () = assert!(core::mem::align_of::<libc::cmsghdr>() <= core::mem::align_of::<Control>());

/// The control length of a message carrying `fds` descriptors.
fn control_space(fds: usize) -> usize {
    let bytes = u32::try_from(fds * core::mem::size_of::<RawFd>()).expect("at most MAX_FDS descriptors");
    // SAFETY: CMSG_SPACE is arithmetic on its argument.
    let space = unsafe { libc::CMSG_SPACE(bytes) } as usize;
    assert!(space <= CONTROL_LEN, "the control buffer holds MAX_FDS descriptors");
    space
}

/// Send `data` with `fds` as one message on `socket`.
#[allow(unsafe_code)]
fn send(socket: BorrowedFd<'_>, data: &[u8], fds: &[BorrowedFd<'_>]) -> Result<(), SideChannelError> {
    assert!(fds.len() <= MAX_FDS, "a message carries at most {MAX_FDS} descriptors");
    let mut control = Control([0; CONTROL_LEN]);
    // sendmsg only reads through iov_base.
    let mut iov = libc::iovec { iov_base: data.as_ptr().cast_mut().cast(), iov_len: data.len() };
    // SAFETY: msghdr is plain data; all-zero is a valid value of it.
    let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
    msg.msg_iov = &raw mut iov;
    msg.msg_iovlen = 1;
    if !fds.is_empty() {
        msg.msg_control = control.0.as_mut_ptr().cast();
        msg.msg_controllen = control_space(fds.len());
        let fd_bytes = u32::try_from(core::mem::size_of_val(fds)).expect("at most MAX_FDS descriptors");
        // SAFETY: msg_control names `control`, which is aligned for a
        // cmsghdr and holds `control_space(fds.len())` bytes, so the first
        // header and the `fds.len()` descriptors after it are within it.
        unsafe {
            let header = libc::CMSG_FIRSTHDR(&raw const msg);
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(fd_bytes) as usize;
            let slots = libc::CMSG_DATA(header).cast::<RawFd>();
            for (at, fd) in fds.iter().enumerate() {
                slots.add(at).write_unaligned(fd.as_raw_fd());
            }
        }
    }
    // SAFETY: msg names `iov` and `control`, both live across the call; the
    // socket is open for the borrow.
    let sent = unsafe { libc::sendmsg(socket.as_raw_fd(), &raw const msg, libc::MSG_NOSIGNAL) };
    match usize::try_from(sent) {
        Ok(sent) if sent == data.len() => Ok(()),
        Ok(sent) => Err(SideChannelError::SendFailed(io::Error::other(format!("sent {sent} of {} bytes", data.len())))),
        Err(_) => {
            let error = io::Error::last_os_error();
            Err(if error.kind() == io::ErrorKind::WouldBlock { SideChannelError::WouldBlock } else { SideChannelError::SendFailed(error) })
        }
    }
}

/// One received message: how many bytes of data, and its descriptors.
struct Received {
    len: usize,
    fds: [Option<OwnedFd>; MAX_FDS],
}

impl Received {
    /// The message's descriptors, when it carries exactly `N`.
    fn exactly<const N: usize>(self) -> Result<[OwnedFd; N], SideChannelError> {
        let fds: Vec<OwnedFd> = self.fds.into_iter().flatten().collect();
        let actual = fds.len();
        <[OwnedFd; N]>::try_from(fds).map_err(|_| SideChannelError::WrongFdCount { expected: N, actual })
    }
}

/// Receive one message from `socket` into `data`. Every descriptor the
/// kernel hands over is owned before anything is checked, so none leaks on
/// a refusal.
#[allow(unsafe_code)]
fn recv(socket: BorrowedFd<'_>, data: &mut [u8]) -> Result<Received, SideChannelError> {
    let mut control = Control([0; CONTROL_LEN]);
    let mut iov = libc::iovec { iov_base: data.as_mut_ptr().cast(), iov_len: data.len() };
    // SAFETY: msghdr is plain data; all-zero is a valid value of it.
    let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
    msg.msg_iov = &raw mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.0.as_mut_ptr().cast();
    msg.msg_controllen = CONTROL_LEN;

    // SAFETY: msg names `iov` (writable, `data.len()` bytes) and `control`
    // (writable, `CONTROL_LEN` bytes), both live across the call.
    let received = unsafe { libc::recvmsg(socket.as_raw_fd(), &raw mut msg, libc::MSG_CMSG_CLOEXEC) };
    let Ok(len) = usize::try_from(received) else {
        let error = io::Error::last_os_error();
        return Err(if error.kind() == io::ErrorKind::WouldBlock { SideChannelError::WouldBlock } else { SideChannelError::RecvFailed(error) });
    };

    let mut fds: [Option<OwnedFd>; MAX_FDS] = [None, None];
    let mut taken = 0;
    let mut excess = false;
    // SAFETY: the kernel wrote `msg_controllen` bytes of well-formed control
    // messages into `control`, which is aligned for a cmsghdr; the CMSG
    // macros walk exactly those. Each SCM_RIGHTS descriptor is a new, open
    // descriptor this process now owns, read once.
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(&raw const msg);
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let bytes = (*header).cmsg_len.saturating_sub(libc::CMSG_LEN(0) as usize);
                let slots = libc::CMSG_DATA(header).cast::<RawFd>();
                for at in 0..bytes / core::mem::size_of::<RawFd>() {
                    let owned = OwnedFd::from_raw_fd(slots.add(at).read_unaligned());
                    match fds.get_mut(taken) {
                        Some(slot) => {
                            *slot = Some(owned);
                            taken += 1;
                        }
                        None => excess = true,
                    }
                }
            }
            header = libc::CMSG_NXTHDR(&raw const msg, header);
        }
    }

    if excess || msg.msg_flags & libc::MSG_CTRUNC != 0 {
        return Err(SideChannelError::ControlTruncated);
    }
    if msg.msg_flags & libc::MSG_TRUNC != 0 {
        return Err(SideChannelError::InvalidTag);
    }
    if len == 0 && !data.is_empty() && taken == 0 {
        return Err(SideChannelError::Closed);
    }
    Ok(Received { len, fds })
}

// ── The pair ────────────────────────────────────────────────────

/// A DMA-BUF's descriptors as they cross: the buffer's, and its fence's
/// when it has one.
#[derive(Debug)]
pub struct BufferFds {
    pub buffer: OwnedFd,
    pub fence: Option<OwnedFd>,
}

/// The message kind byte of an arena's two memfds.
const ARENA_FDS: u8 = 0x01;
/// The message kind byte of a DMA-BUF's descriptors; the buffer's payload
/// id follows it.
const BUFFER_FDS: u8 = 0x02;
const BUFFER_MESSAGE_LEN: usize = 2;

/// One end of the pair.
pub struct SideChannel {
    fd: OwnedFd,
}

impl From<OwnedFd> for SideChannel {
    /// The end `fd` is, received from the peer.
    fn from(fd: OwnedFd) -> Self {
        Self { fd }
    }
}

impl AsFd for SideChannel {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

impl SideChannel {
    /// A connected, non-blocking, close-on-exec pair.
    ///
    /// # Errors
    ///
    /// `CreateFailed` when `socketpair` fails.
    #[allow(unsafe_code)]
    pub fn create_pair() -> Result<(SideChannel, SideChannel), SideChannelError> {
        let mut fds: [RawFd; 2] = [-1; 2];
        // SAFETY: `fds` is the two-element array socketpair writes.
        let rc = unsafe {
            libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, 0, fds.as_mut_ptr())
        };
        if rc != 0 {
            return Err(SideChannelError::CreateFailed(io::Error::last_os_error()));
        }
        // SAFETY: socketpair succeeded, so both are new, open descriptors
        // nothing else owns.
        let [one, other] = fds.map(|fd| unsafe { OwnedFd::from_raw_fd(fd) });
        Ok((SideChannel { fd: one }, SideChannel { fd: other }))
    }

    /// Send the descriptors of the DMA-BUF `payload_id` names (its
    /// `DmaBufRef::payload_id`): the buffer's, and its fence's when it has
    /// one, as one message, so their receiver gets both or neither.
    ///
    /// # Errors
    ///
    /// `WouldBlock` when the pair's queue is full; `SendFailed`. Nothing
    /// was queued either way.
    pub fn send_buffer_fds(&self, payload_id: u8, buffer: BorrowedFd<'_>, fence: Option<BorrowedFd<'_>>) -> Result<(), SideChannelError> {
        let message = [BUFFER_FDS, payload_id];
        match fence {
            Some(fence) => send(self.as_fd(), &message, &[buffer, fence]),
            None => send(self.as_fd(), &message, &[buffer]),
        }
    }

    /// Receive the next DMA-BUF's descriptors, and the payload id they
    /// were sent for.
    ///
    /// # Errors
    ///
    /// `WouldBlock` when none is queued; `UnexpectedTag`, `InvalidTag` or
    /// `WrongFdCount` for a message that is not a buffer's descriptor with
    /// at most its fence's.
    pub fn recv_buffer_fds(&self) -> Result<(u8, BufferFds), SideChannelError> {
        let mut message = [0u8; BUFFER_MESSAGE_LEN];
        let received = recv(self.as_fd(), &mut message)?;
        if received.len != BUFFER_MESSAGE_LEN {
            return Err(SideChannelError::InvalidTag);
        }
        let [kind, payload_id] = message;
        if kind != BUFFER_FDS {
            return Err(SideChannelError::UnexpectedTag(kind));
        }
        match received.fds {
            [Some(buffer), fence] => Ok((payload_id, BufferFds { buffer, fence })),
            [None, _] => Err(SideChannelError::WrongFdCount { expected: 1, actual: 0 }),
        }
    }

    /// Send an arena's two memfds as one message: its receiver gets both or
    /// neither.
    ///
    /// # Errors
    ///
    /// `WouldBlock` when the pair's queue is full; `SendFailed`.
    pub fn send_arena_fds(&self, arena_fd: BorrowedFd<'_>, states_fd: BorrowedFd<'_>) -> Result<(), SideChannelError> {
        send(self.as_fd(), &[ARENA_FDS], &[arena_fd, states_fd])
    }

    /// Receive an arena's two memfds: the arena's, then its states'.
    ///
    /// # Errors
    ///
    /// `WouldBlock` when none is queued; `UnexpectedTag` or `WrongFdCount`
    /// for a message that is not an arena's.
    pub fn recv_arena_fds(&self) -> Result<(OwnedFd, OwnedFd), SideChannelError> {
        let mut kind = [0u8; 1];
        let received = recv(self.as_fd(), &mut kind)?;
        if received.len != 1 || kind[0] != ARENA_FDS {
            return Err(SideChannelError::UnexpectedTag(kind[0]));
        }
        let [arena_fd, states_fd] = received.exactly()?;
        Ok((arena_fd, states_fd))
    }
}

// ── Passing the dialler its end, over the connection ────────────

/// The byte a listener writes on the connection, after the handshake, when
/// the session negotiated shared-memory streaming: with the dialler's end
/// of the pair attached, or alone when the listener has none to give.
const OFFERED: u8 = 0x01;
const NOT_OFFERED: u8 = 0x00;

/// Listener: tell the dialler whether it gets a side channel, passing its
/// end when it does. Exactly one byte is written either way, so the
/// dialler always knows where the connection's first frame starts.
///
/// # Errors
///
/// `SendFailed`, after which the connection cannot carry the session.
pub async fn offer_over_stream(stream: &tokio::net::UnixStream, end: Option<&SideChannel>) -> Result<(), SideChannelError> {
    loop {
        stream.writable().await.map_err(SideChannelError::SendFailed)?;
        let offered = stream.try_io(tokio::io::Interest::WRITABLE, || {
            let sent = match end {
                Some(end) => send(stream.as_fd(), &[OFFERED], &[end.as_fd()]),
                None => send(stream.as_fd(), &[NOT_OFFERED], &[]),
            };
            match sent {
                Err(SideChannelError::WouldBlock) => Err(io::ErrorKind::WouldBlock.into()),
                other => Ok(other),
            }
        });
        match offered {
            Ok(sent) => return sent,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(SideChannelError::SendFailed(error)),
        }
    }
}

/// Dialler: read the listener's offer ([`offer_over_stream`]): its end of
/// the pair, or none.
///
/// # Errors
///
/// `Closed`, `RecvFailed`, or a byte that is no offer; the connection
/// cannot carry the session after any of them.
pub async fn accept_from_stream(stream: &tokio::net::UnixStream) -> Result<Option<SideChannel>, SideChannelError> {
    loop {
        stream.readable().await.map_err(SideChannelError::RecvFailed)?;
        let mut kind = [0u8; 1];
        let received = stream.try_io(tokio::io::Interest::READABLE, || match recv(stream.as_fd(), &mut kind) {
            Err(SideChannelError::WouldBlock) => Err(io::ErrorKind::WouldBlock.into()),
            other => Ok(other),
        });
        let received = match received {
            Ok(received) => received?,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(SideChannelError::RecvFailed(error)),
        };
        return match kind[0] {
            OFFERED => received.exactly().map(|[end]| Some(SideChannel::from(end))),
            NOT_OFFERED => received.exactly::<0>().map(|[]| None),
            other => Err(SideChannelError::UnexpectedTag(other)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memfd() -> OwnedFd {
        crate::v4::streaming::memfd::create_arena_memfd("sidechannel_test", 4096).expect("a memfd")
    }

    #[test]
    fn a_buffers_descriptors_arrive_together_named_and_close_on_exec() {
        let (ours, theirs) = SideChannel::create_pair().unwrap();
        let (buffer, fence) = (memfd(), memfd());
        ours.send_buffer_fds(9, buffer.as_fd(), Some(fence.as_fd())).unwrap();
        ours.send_buffer_fds(10, buffer.as_fd(), None).unwrap();

        let (payload_id, fenced) = theirs.recv_buffer_fds().unwrap();
        assert_eq!(payload_id, 9);
        let fence = fenced.fence.expect("the fence came with its buffer");
        for received in [&fenced.buffer, &fence] {
            // SAFETY: F_GETFD reads the descriptor's flags.
            #[allow(unsafe_code)]
            let flags = unsafe { libc::fcntl(received.as_raw_fd(), libc::F_GETFD) };
            assert_ne!(flags & libc::FD_CLOEXEC, 0);
        }
        let (payload_id, bare) = theirs.recv_buffer_fds().unwrap();
        assert_eq!((payload_id, bare.fence.is_none()), (10, true));
    }

    #[test]
    fn nothing_queued_is_would_block_and_a_closed_peer_is_closed() {
        let (ours, theirs) = SideChannel::create_pair().unwrap();
        assert!(matches!(ours.recv_arena_fds(), Err(SideChannelError::WouldBlock)));
        drop(theirs);
        assert!(matches!(ours.recv_arena_fds(), Err(SideChannelError::Closed)));
    }

    #[test]
    fn a_message_with_other_than_its_descriptors_is_refused() {
        let (ours, theirs) = SideChannel::create_pair().unwrap();
        let fd = memfd();
        // An arena message with one descriptor.
        send(ours.as_fd(), &[ARENA_FDS], &[fd.as_fd()]).unwrap();
        assert!(matches!(theirs.recv_arena_fds(), Err(SideChannelError::WrongFdCount { expected: 2, actual: 1 })));
        // A buffer's message with none, and an arena's where a buffer's
        // is expected.
        send(ours.as_fd(), &[BUFFER_FDS, 1], &[]).unwrap();
        assert!(matches!(theirs.recv_buffer_fds(), Err(SideChannelError::WrongFdCount { expected: 1, actual: 0 })));
        send(ours.as_fd(), &[ARENA_FDS, 1], &[fd.as_fd()]).unwrap();
        assert!(matches!(theirs.recv_buffer_fds(), Err(SideChannelError::UnexpectedTag(ARENA_FDS))));
    }

    #[tokio::test]
    async fn an_offer_passes_the_end_or_says_there_is_none() {
        let (listener, dialler) = tokio::net::UnixStream::pair().unwrap();
        let (kept, given) = SideChannel::create_pair().unwrap();
        // What is queued on the pair before the end is passed is there
        // when the end arrives.
        let (arena, states) = (memfd(), memfd());
        kept.send_arena_fds(arena.as_fd(), states.as_fd()).unwrap();
        offer_over_stream(&listener, Some(&given)).await.unwrap();
        let end = accept_from_stream(&dialler).await.unwrap().expect("an end was offered");
        end.recv_arena_fds().expect("the arena's fds were already queued");

        offer_over_stream(&listener, None).await.unwrap();
        assert!(accept_from_stream(&dialler).await.unwrap().is_none());
    }
}
