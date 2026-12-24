/-
Meowse formal/lean/QueueFairness.lean -- FIFO queue fairness (Lean 4, core only).

Model: a queue is a List; enqueue appends at the tail, dequeue takes the
head.  This abstracts the "send while running queues behind the current
turn" behaviour (formal/TurnLifecycle.tla SendWhileRunning) and any FIFO
work queue: earlier arrivals are served earlier, and an element at
position i reaches the head after exactly i dequeues (bounded wait, no
starvation as long as dequeues keep happening).

No Mathlib, no sorry.  Check:  lean formal/lean/QueueFairness.lean
-/

namespace Meowse.Queue

def enqueue {α : Type} (q : List α) (x : α) : List α := q ++ [x]

def dequeue {α : Type} : List α → Option (α × List α)
  | [] => none
  | x :: q => some (x, q)

theorem enqueue_length {α : Type} (q : List α) (x : α) :
    (enqueue q x).length = q.length + 1 := by
  simp [enqueue]

theorem dequeue_enqueue_empty {α : Type} (x : α) :
    dequeue (enqueue [] x) = some (x, []) := rfl

/-- Enqueueing never changes who is at the head of a non-empty queue:
    newcomers cannot jump ahead of whoever is already waiting. -/
theorem enqueue_preserves_head {α : Type} {q : List α} (hq : q ≠ [])
    (x : α) : (enqueue q x).head? = q.head? := by
  cases q with
  | nil => exact absurd rfl hq
  | cons y ys => rfl

/-- FIFO order for two arrivals: the first enqueued is dequeued first,
    the second stays queued behind it. -/
theorem fifo_two {α : Type} (a b : α) :
    dequeue (enqueue (enqueue [] a) b) = some (a, [b]) := rfl

/-- The newly enqueued element lands exactly at the tail position. -/
theorem enqueue_at_tail {α : Type} (q : List α) (x : α) :
    (enqueue q x)[q.length]? = some x := by
  simp [enqueue]

/-- Bounded wait / fairness: an element at position i is at the head
    after i dequeues (drop i).  Nobody waits forever behind later
    arrivals, because enqueue only appends (enqueue_preserves_head)
    and each dequeue strictly reduces the position. -/
theorem head_after_wait {α : Type} :
    ∀ (i : Nat) (q : List α) (x : α), q[i]? = some x → (q.drop i).head? = some x
  | 0, [], _, h => by simp at h
  | 0, _ :: _, _, h => by simpa using h
  | _ + 1, [], _, h => by simp at h
  | i + 1, _ :: q, x, h => head_after_wait i q x (by simpa using h)

/-- The wait bound is finite: a queued element's position is always
    strictly inside the queue. -/
theorem wait_bounded {α : Type} :
    ∀ (i : Nat) (q : List α) (x : α), q[i]? = some x → i < q.length
  | 0, [], _, h => by simp at h
  | 0, _ :: _, _, _ => Nat.zero_lt_succ _
  | _ + 1, [], _, h => by simp at h
  | i + 1, _ :: q, x, h =>
      Nat.succ_lt_succ (wait_bounded i q x (by simpa using h))

/-- Dequeue shrinks the queue by exactly one (progress measure). -/
theorem dequeue_shrinks {α : Type} {q : List α} {x : α} {rest : List α}
    (h : dequeue q = some (x, rest)) : rest.length + 1 = q.length := by
  cases q with
  | nil => simp [dequeue] at h
  | cons y ys =>
      simp [dequeue] at h
      obtain ⟨_, rfl⟩ := h
      rfl

end Meowse.Queue
