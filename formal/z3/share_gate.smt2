; Meowse share gate, SMT-LIB form of the first checks in
; check_constraints.py (the Python file is the authoritative list).
; conn: 0=none 1=connected 2=blocked ; rule: 0=ask 1=coordination 2=work
; Claim: under rule=ask without approval, canSend is impossible, and a
; blocked peer can never be sent to.  Asserting a counterexample must
; be UNSAT.  Run:  z3 formal/z3/share_gate.smt2   (expect: unsat)
(declare-const conn Int)
(declare-const rule Int)
(declare-const pending Bool)
(declare-const approved Bool)
(define-fun canSend ((c Int) (r Int) (p Bool) (a Bool)) Bool
  (and (= c 1) p (or (not (= r 0)) a)))
(assert (and (<= 0 conn) (<= conn 2) (<= 0 rule) (<= rule 2)))
(assert
  (or
    ; counterexample 1: ask + unapproved yet sends
    (and (= rule 0) (not approved) (canSend conn rule pending approved))
    ; counterexample 2: blocked yet sends
    (and (= conn 2) (canSend conn rule pending approved))))
(check-sat)
