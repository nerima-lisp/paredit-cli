--------------------- MODULE MultiFileCheckpointTx ---------------------
EXTENDS Naturals, FiniteSets

CONSTANT Files
VARIABLES phase, staged, published, pending, contents, conflicted, failed

vars == <<phase, staged, published, pending, contents, conflicted, failed>>

Init ==
    /\ phase = "stage"
    /\ staged = {}
    /\ published = {}
    /\ pending = Files
    /\ contents = [f \in Files |-> "old"]
    /\ conflicted = {}
    /\ failed = {}

Stage(f) ==
    /\ phase = "stage" /\ f \in pending
    /\ staged' = staged \cup {f}
    /\ pending' = pending \ {f}
    /\ UNCHANGED <<phase, published, contents, conflicted, failed>>

BeginPublish ==
    /\ phase = "stage" /\ pending = {}
    /\ phase' = "publish" /\ pending' = Files
    /\ UNCHANGED <<staged, published, contents, conflicted, failed>>

Publish(f) ==
    /\ phase = "publish" /\ f \in pending /\ conflicted = {}
    /\ contents' = [contents EXCEPT ![f] = "new"]
    /\ published' = published \cup {f}
    /\ pending' = pending \ {f}
    /\ UNCHANGED <<phase, staged, conflicted, failed>>

Conflict(f) ==
    /\ phase \in {"publish", "rollback"} /\ f \in Files \ conflicted
    /\ contents' = [contents EXCEPT ![f] = "external"]
    /\ conflicted' = conflicted \cup {f}
    /\ UNCHANGED <<phase, staged, published, pending, failed>>

Fail ==
    /\ phase \in {"stage", "publish"}
    /\ phase' = "rollback" /\ pending' = published
    /\ UNCHANGED <<staged, published, contents, conflicted, failed>>

Rollback(f) ==
    /\ phase = "rollback" /\ f \in pending /\ f \notin conflicted
    /\ contents' = [contents EXCEPT ![f] = "old"]
    /\ pending' = pending \ {f}
    /\ published' = published \ {f}
    /\ UNCHANGED <<phase, staged, conflicted, failed>>

RollbackFailed(f) ==
    /\ phase = "rollback" /\ f \in pending
    /\ failed' = failed \cup {f}
    /\ pending' = pending \ {f}
    /\ UNCHANGED <<phase, staged, published, contents, conflicted>>

Finish ==
    /\ phase \in {"publish", "rollback"} /\ pending = {}
    /\ phase = "publish" => conflicted = {}
    /\ phase' = IF phase = "publish" THEN "committed" ELSE "aborted"
    /\ UNCHANGED <<staged, published, pending, contents, conflicted, failed>>

Next == (\E f \in Files: Stage(f) \/ Publish(f) \/ Conflict(f) \/ Rollback(f) \/ RollbackFailed(f))
        \/ BeginPublish \/ Fail \/ Finish
Spec == Init /\ [][Next]_vars

TypeOK == /\ phase \in {"stage", "publish", "rollback", "committed", "aborted"}
          /\ staged \subseteq Files /\ published \subseteq staged
          /\ pending \subseteq Files /\ conflicted \subseteq Files
          /\ failed \subseteq Files
          /\ contents \in [Files -> {"old", "new", "external"}]
StageBeforePublish == published # {} => staged = Files
CommitComplete == phase = "committed" => \A f \in Files: contents[f] = "new"
AbortRestores == phase = "aborted" => \A f \in Files \ (conflicted \cup failed): contents[f] = "old"
ConflictPreserved == \A f \in conflicted: contents[f] = "external"
=============================================================================
