; Z3 SMT-LIB2 check of write/execution/confinement authority rules across all invocation surfaces
(declare-datatypes () ((Effect PureRead SourceWrite ArtifactWrite ArchiveExtract CacheMutate CheckpointDelete ExternalExec ResidentServer)))
(declare-datatypes () ((Surface CliDirect McpDedicated McpRun HttpServe Lsp)))

(declare-const eff Effect)
(declare-const surf Surface)
(declare-const read_only Bool)
(declare-const dry_run Bool)
(declare-const has_root Bool)
(declare-const target_in_root Bool)
(declare-const has_double_dash Bool)
(declare-const path_starts_with_dash Bool)

; True side-effect predicates
(define-fun mutates_disk ((e Effect)) Bool
  (or (= e SourceWrite) (= e ArtifactWrite) (= e ArchiveExtract) (= e CacheMutate) (= e CheckpointDelete)))

(define-fun executes_or_serves ((e Effect)) Bool
  (or (= e ExternalExec) (= e ResidentServer)))

; --- Check 1: Current 4-flag denylist policy (demonstrate counterexamples) ---
; Current policy only classifies SourceWrite (via --write/--fix/config init/create-checkpoint/delete-checkpoint) as write in MCP --read-only,
; leaving ArtifactWrite (--write-baseline/--manifest-out/--to-ring/--save-baseline), ArchiveExtract, CacheMutate, ExternalExec, ResidentServer allowed!
(push)
(define-fun current_mcp_allowed ((e Effect) (ro Bool)) Bool
  (not (and ro (= e SourceWrite))))

(assert (= surf McpRun))
(assert read_only)
(assert (current_mcp_allowed eff read_only))
(assert (or (mutates_disk eff) (executes_or_serves eff)))
(echo "=== Check 1: Current MCP --read-only bypass counterexample (expect sat) ===")
(check-sat)
(get-value (eff surf read_only))
(pop)

; --- Check 2: Proposed unified fail-closed authority policy (prove unsat = zero bypasses) ---
(push)
(define-fun unified_allowed
  ((e Effect) (s Surface) (ro Bool) (dr Bool) (hr Bool) (in_root Bool) (dd Bool) (dash_path Bool)) Bool
  (and
    ; Rule 1: read_only forbids ALL disk mutations, external code execution, and spawning resident servers
    (=> ro (and (not (mutates_disk e)) (not (executes_or_serves e))))
    ; Rule 2: dry_run forbids ALL disk mutations (source, artifact, archive, cache, checkpoint delete)
    (=> dr (not (mutates_disk e)))
    ; Rule 3: MCP and HttpServe forbid spawning nested ResidentServer unconditionally, and forbid ExternalExec unless explicitly entitled (never in HttpServe; never in read_only)
    (=> (or (= s McpDedicated) (= s McpRun) (= s HttpServe)) (not (= e ResidentServer)))
    (=> (= s HttpServe) (and (not (mutates_disk e)) (not (= e ExternalExec))))
    ; Rule 4: Whenever root confinement is active (mandatory on MCP/HttpServe when --root is configured, and on refactor root guards), target must be inside root
    (=> hr in_root)
    ; Rule 5: MCP dedicated tools require `--` separator (or reject leading `-` paths) so positional paths cannot inject flags
    (=> (= s McpDedicated) (or dd (not dash_path)))
  ))

; Assert unified policy holds AND search for ANY safety violation
(assert (unified_allowed eff surf read_only dry_run has_root target_in_root has_double_dash path_starts_with_dash))
(assert
  (or
    ; Violation A: disk mutated or external exec/server ran under read_only
    (and read_only (or (mutates_disk eff) (executes_or_serves eff)))
    ; Violation B: disk mutated under dry_run
    (and dry_run (mutates_disk eff))
    ; Violation C: HttpServe mutated disk or ran external code/server
    (and (= surf HttpServe) (or (mutates_disk eff) (executes_or_serves eff)))
    ; Violation D: escaped configured workspace root
    (and has_root (not target_in_root))
    ; Violation E: MCP dedicated tool allowed flag injection via leading-dash path without `--`
    (and (= surf McpDedicated) path_starts_with_dash (not has_double_dash))
  ))
(echo "=== Check 2: Unified policy violation search (expect unsat) ===")
(check-sat)
(pop)
