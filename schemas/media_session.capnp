@0xec98750497115e4b;

# The immutable pairwise binding for a held-group ring.
struct RingBinding {
  groupId @0 :Data;
  callId @1 :Text;
  initiator @2 :Text;
  recipient @3 :Text;
  initiatorGeneration @4 :Data;
  recipientGeneration @5 :Data;
  expiresAtMs @6 :Int64;
  seq @7 :UInt64;
  callNonce @8 :Data;
}

struct RingRosterMember {
  identity @0 :Text;
  membershipGeneration @1 :Data;
}

# 0x0215. A re-offer preserves the application binding and sequence.
struct RingOffer {
  binding @0 :RingBinding;
  kind @1 :UInt8;
  invitees @2 :List(Text);
  roster @3 :List(RingRosterMember);
}

# 0x0216. The recipient's authenticated confirmation of a published ring.
struct RingAck {
  binding @0 :RingBinding;
  offerSeq @1 :UInt64;
}

# 0x0217. The initiator's terminal transition for this offer.
struct RingCancel {
  binding @0 :RingBinding;
  terminalSeq @1 :UInt64;
}
