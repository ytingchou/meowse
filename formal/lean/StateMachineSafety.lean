/-
Meowse formal/lean/StateMachineSafety.lean -- state-machine safety
(Lean 4, core only, no Mathlib, no sorry).

Two models, mirroring the TLA+ specs in formal/ so the same invariants
are checked by three independent routes (TLC, Python BFS mirror, Lean
induction):

1. Turn lifecycle (formal/TurnLifecycle.tla): transitions as an
   inductive relation; the safety invariant is proved for every
   reachable state by induction -- queued only while running,
   running/interrupted always have a recorded message, idle has
   no queue.  Duplicate resend is the identity transition, so it
   provably cannot grow the message count.

2. Share gate (formal/NetworkShare.tla): canSend is the ask-first
   gate; proved by exhaustive case analysis that ask-without-approval
   never sends, blocked never sends, and anything that sends was
   connected + pending + (rule /= ask or approved).  Invite codes
   are one-time: only an issued code can be accepted.

Check:  lean formal/lean/StateMachineSafety.lean
-/

namespace Meowse.Turn

inductive Phase | idle | running | interrupted
  deriving DecidableEq, Repr

structure State where
  phase : Phase
  msgs : Nat
  queued : Bool
  seen : Bool
  deriving Repr

def initState : State := ⟨.idle, 0, false, false⟩

/-- Transitions mirror formal/TurnLifecycle.tla one-for-one. -/
inductive Step : State → State → Prop
  | sendNew {s : State} (h : s.phase = .idle ∨ s.phase = .interrupted) :
      Step s { s with phase := .running, msgs := s.msgs + 1, seen := true }
  | sendWhileRunning {s : State} (h : s.phase = .running)
      (hq : s.queued = false) :
      Step s { s with queued := true, msgs := s.msgs + 1 }
  | sendDuplicate {s : State} (h : s.seen = true) :
      Step s s
  | complete {s : State} (h : s.phase = .running) :
      Step s { s with
        phase := if s.queued then .running else .idle,
        queued := false, seen := s.queued }
  | failSpawn {s : State} (h : s.phase = .running) :
      Step s { s with phase := .interrupted, queued := false }
  | restart {s : State} :
      Step s { s with
        phase := if s.phase = .running then .interrupted else s.phase,
        queued := false }
  | resume {s : State} (h : s.phase = .interrupted) :
      Step s { s with phase := .running }

def Inv (s : State) : Prop :=
  (s.queued = true → s.phase = .running) ∧
  (s.phase = .running → 1 ≤ s.msgs) ∧
  (s.phase = .interrupted → 1 ≤ s.msgs) ∧
  (s.phase = .idle → s.queued = false)

theorem init_inv : Inv initState := by
  refine ⟨?_, ?_, ?_, ?_⟩ <;> simp [initState]

theorem step_preserves {s s' : State} (hInv : Inv s) (h : Step s s') :
    Inv s' := by
  obtain ⟨h1, h2, h3, h4⟩ := hInv
  cases h with
  | sendNew h =>
      refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all
  | sendWhileRunning h hq =>
      refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all
  | sendDuplicate h =>
      exact ⟨h1, h2, h3, h4⟩
  | complete h =>
      by_cases hq : s.queued = true <;>
        refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all
  | failSpawn h =>
      refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all
  | restart =>
      by_cases hr : s.phase = .running <;>
        refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all
  | resume h =>
      refine ⟨?_, ?_, ?_, ?_⟩ <;> simp_all

inductive Reachable : State → Prop
  | init : Reachable initState
  | step {s s' : State} : Reachable s → Step s s' → Reachable s'

/-- Safety: every reachable turn state satisfies the invariant.
    This is the Lean counterpart of the TurnLifecycle.tla invariants
    QueuedImpliesRunning / RunningHasMessage / InterruptedHasMessage /
    IdleHasNoQueue. -/
theorem reachable_inv {s : State} (h : Reachable s) : Inv s := by
  induction h with
  | init => exact init_inv
  | step _ hstep ih => exact step_preserves ih hstep

/-- Idempotent resend: when the client id was already seen, the
    duplicate transition exists and is the identity on the whole
    state, so the message count provably does not grow
    (DuplicateNeverGrows in TurnLifecycle.tla). -/
theorem duplicate_never_grows {s : State} (h : s.seen = true) :
    ∃ s', Step s s' ∧ s' = s ∧ s'.msgs = s.msgs :=
  ⟨s, Step.sendDuplicate h, rfl, rfl⟩

end Meowse.Turn

namespace Meowse.ShareGate

inductive Conn | none | connected | blocked
  deriving DecidableEq, Repr

inductive Rule | ask | coordination | work
  deriving DecidableEq, Repr

/-- The ask-first send gate (formal/NetworkShare.tla SendShare). -/
def canSend : Conn → Rule → Bool → Bool → Bool
  | .connected, .ask, pending, approved => pending && approved
  | .connected, _, pending, _ => pending
  | _, _, _, _ => false

/-- Ask-first: under rule=ask without owner approval, sending is
    impossible -- for every connection state. -/
theorem ask_unapproved_never_sends (conn : Conn) (pending : Bool) :
    canSend conn .ask pending false = false := by
  cases conn <;> cases pending <;> rfl

/-- Block wins over everything: a blocked peer can never be sent to,
    whatever the rule or approval state. -/
theorem blocked_never_sends (rule : Rule) (pending approved : Bool) :
    canSend .blocked rule pending approved = false := by
  cases rule <;> cases pending <;> cases approved <;> rfl

theorem disconnected_never_sends (rule : Rule) (pending approved : Bool) :
    canSend .none rule pending approved = false := by
  cases rule <;> cases pending <;> cases approved <;> rfl

/-- Converse: anything that can send really was connected, pending,
    and either not under ask or owner-approved.  No fourth path. -/
theorem send_implies_gate {conn : Conn} {rule : Rule}
    {pending approved : Bool}
    (h : canSend conn rule pending approved = true) :
    conn = .connected ∧ pending = true ∧ (rule ≠ .ask ∨ approved = true) := by
  cases conn <;> cases rule <;> cases pending <;> cases approved <;>
    simp_all [canSend]

/-- The gate is not vacuous: ask + approved can send, and
    coordination/work can send without per-share approval. -/
theorem gate_admits_legitimate :
    canSend .connected .ask true true = true ∧
    canSend .connected .coordination true false = true ∧
    canSend .connected .work true false = true := ⟨rfl, rfl, rfl⟩

inductive Invite | none | issued | used | expired
  deriving DecidableEq, Repr

/-- One-time invite codes: only a currently-issued code is accepted;
    used / expired / absent codes are always rejected. -/
def canAccept : Invite → Bool
  | .issued => true
  | _ => false

theorem invite_one_time :
    canAccept .issued = true ∧ canAccept .used = false ∧
    canAccept .expired = false ∧ canAccept .none = false :=
  ⟨rfl, rfl, rfl, rfl⟩

theorem accept_implies_issued {invite : Invite}
    (h : canAccept invite = true) : invite = .issued := by
  cases invite <;> simp_all [canAccept]

end Meowse.ShareGate
