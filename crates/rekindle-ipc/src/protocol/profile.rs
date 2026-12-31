//! Our own profile, and what a friend's shows, carried as
//! `IpcRequest::Profile`: the name, the bio and the picture.
//!
//! Our name, our bio and our picture are the user's own to change, never an
//! agent's. Text the user wrote reaches no log: only its length does.

use rekindle_types::image_kind::ImageKind;

use super::request::{domain, request};
use super::AgentCapability;

request! {
    /// Change the name we show: the identity's database, the registry and
    /// profile subkey 0. The name as stored.
    SetNickname { display_name: String },
    "ProfileSetNickname", Write, Authenticated, None => String
}

impl std::fmt::Debug for SetNickname {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetNickname")
            .field("display_name_len", &self.display_name.len())
            .finish()
    }
}

request! {
    /// Our bio (plan E7.2: `identity.bio`); `None` when we have none.
    #[derive(Debug)]
    BioGet,
    "ProfileBioGet", Query, Authenticated, Some(AgentCapability::IdentityRead) => Option<String>
}

request! {
    /// A friend's bio as their last `ProfileBio` stated it (plan E7.2:
    /// `friends.bio`); `None` when they sent none.
    #[derive(Debug)]
    FriendBioGet { public_key: String },
    "FriendBioGet", Query, Authenticated, Some(AgentCapability::FriendsRead) => Option<String>
}

request! {
    /// Change our bio (plan E7.2): blank removes it; 190 characters at most.
    /// It goes to every accepted friend as a ratchet-sealed `ProfileBio`,
    /// never in the profile record. The bio as stored.
    SetBio { bio: String },
    "ProfileSetBio", Write, Authenticated, None => Option<String>
}

impl std::fmt::Debug for SetBio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetBio")
            .field("bio_len", &self.bio.chars().count())
            .finish()
    }
}

request! {
    /// Change our avatar: the image, of the kind its sender declares (the
    /// file picker's MIME type, the file's extension), is decoded by
    /// `rekindle-image` as that kind only, made a 128 px WebP, saved and
    /// published to profile subkey 3.
    SetAvatar { image: Vec<u8>, kind: ImageKind },
    "ProfileSetAvatar", Write, Authenticated, None => ()
}

impl std::fmt::Debug for SetAvatar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetAvatar")
            .field("image_len", &self.image.len())
            .field("kind", &self.kind)
            .finish()
    }
}

request! {
    /// Our own or a friend's avatar (WebP bytes), from the database.
    #[derive(Debug)]
    AvatarGet { public_key: String },
    "AvatarGet", Query, Authenticated, Some(AgentCapability::IdentityRead) => Option<Vec<u8>>
}

domain! {
    /// A request about a profile. The order is the wire: a request is added
    /// at the end.
    ProfileRequest in Profile {
        SetNickname,
        BioGet,
        FriendBioGet,
        SetBio,
        SetAvatar,
        AvatarGet,
    }
}
