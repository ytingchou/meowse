/-
Meowse formal/lean/VirtualWindow.lean -- virtualised-list window arithmetic
(Lean 4, core only).

Model: a virtualised list renders rows [start, windowEnd start size total)
where windowEnd clamps at the total row count, and clampStart keeps the
window start inside [0, total - size].  Properties proved: the window
never runs past the end, consecutive windows do not overlap (no row is
rendered twice / no flicker from double-render), clamping is idempotent
(re-rendering with the same scroll offset does not move the window --
the no-flicker stability property), and a valid start is left untouched.

This is a model of the window arithmetic, not a proof about any specific
rendering code.  No Mathlib, no sorry.
Check:  lean formal/lean/VirtualWindow.lean
-/

namespace Meowse.VirtualWindow

def windowEnd (start size total : Nat) : Nat := min (start + size) total

def clampStart (start size total : Nat) : Nat := min start (total - size)

theorem windowEnd_le_total (s w n : Nat) : windowEnd s w n ≤ n := by
  unfold windowEnd; omega

theorem start_le_windowEnd {s w n : Nat} (h : s ≤ n) :
    s ≤ windowEnd s w n := by
  unfold windowEnd; omega

/-- Every rendered row is a real row and inside the window span. -/
theorem row_in_window_bounds {s w n i : Nat}
    (_hlo : s ≤ i) (hhi : i < windowEnd s w n) : i < n ∧ i < s + w := by
  unfold windowEnd at hhi; omega

/-- Consecutive windows are disjoint and ordered: every row of the
    window starting at s precedes every row of the next window
    starting at s + w.  No overlap, no double-render. -/
theorem consecutive_windows_disjoint {s w n i j : Nat}
    (hi : s ≤ i ∧ i < windowEnd s w n)
    (hj : s + w ≤ j ∧ j < windowEnd (s + w) w n) : i < j := by
  unfold windowEnd at hi hj; omega

/-- Clamping never moves the start forward and never past the last
    full window. -/
theorem clampStart_bounds (s w n : Nat) :
    clampStart s w n ≤ s ∧ clampStart s w n ≤ n - w := by
  unfold clampStart; omega

/-- No-flicker stability: clamping an already-clamped start changes
    nothing, so re-rendering at the same scroll offset keeps the
    exact same window. -/
theorem clampStart_idempotent (s w n : Nat) :
    clampStart (clampStart s w n) w n = clampStart s w n := by
  unfold clampStart; omega

/-- A start that is already valid is left untouched: scrolling inside
    the valid range does not make the window jump. -/
theorem clampStart_of_valid {s w n : Nat} (h : s ≤ n - w) :
    clampStart s w n = s := by
  unfold clampStart; omega

/-- When the window fits in the list, the clamped window lies fully
    inside the list (no blank tail beyond the last row). -/
theorem clamped_window_inside {s w n : Nat} (h : w ≤ n) :
    clampStart s w n + w ≤ n := by
  unfold clampStart; omega

/-- The clamped window end is consistent: start ≤ end after clamping,
    so the rendered range is never inverted/empty-by-bug when the
    list is non-empty and the window size is positive. -/
theorem clamped_range_not_inverted {s w n : Nat} (hw : 0 < w) (hn : 0 < n) :
    clampStart s w n < windowEnd (clampStart s w n) w n := by
  unfold clampStart windowEnd; omega

end Meowse.VirtualWindow
