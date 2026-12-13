---------------------------- MODULE SwapReveal ----------------------------
\* Design model for the reveal gate.
\* The host command is one-shot. A successful publish consumes it. A blocked
\* press is rejected and also consumes it; the host must press again.
\* Rounds mode publishes only when no assignment is active and the plan is
\* complete. Queue mode has no plan: it publishes when no assignment is active
\* and the queue is done, either because every track finished or because the
\* host stopped it (D-124, D-125).
\* A finished queue has every track settled, and only an active event can
\* finish it. A track is settled only after a turn on it was resolved, and a
\* settled track is never claimed again. The host can stop a queue while the
\* event is paused (D-126).
\* Before the gate, the participant projection never carries a seed owner,
\* title, or comment. An open schedule can show the editor assignment.
\* The presenter starts in stream-safe mode. The host must confirm before names
\* appear, and stream-safe can turn off before or after the publish.
\* D-137: the album art is the host's image. The host can upload or remove it
\* until the reveal. The publish posts it before the album when it is present,
\* and the art never changes after the reveal.
\* SQLite, Discord, files, and wall-clock time are outside the model.
EXTENDS Naturals, FiniteSets, Sequences, TLC

CONSTANTS Participants, Tracks, Owner, NoOne, OpenSchedule, QueueMode

ASSUME Participants # {}
ASSUME Tracks # {}
ASSUME NoOne \notin Participants
ASSUME Owner \in [Tracks -> Participants]
ASSUME OpenSchedule \in BOOLEAN
ASSUME QueueMode \in BOOLEAN

EventStates == {"active", "paused", "revealed"}

OwnerFacts ==
    {[kind |-> "owner", track |-> t, who |-> Owner[t]] : t \in Tracks}

TitleFacts ==
    {[kind |-> "title", track |-> t, who |-> NoOne] : t \in Tracks}

CommentFacts ==
    {[kind |-> "comments", track |-> t, who |-> p] :
        t \in Tracks, p \in Participants}

\* The editor assignment is allowed in an open schedule before the reveal.
\* The seed owner is not an editor of their own track.
AnyAssignmentFacts ==
    {[kind |-> "assignment", track |-> t, who |-> p] :
        t \in Tracks, p \in Participants}

AssignmentFacts ==
    AnyAssignmentFacts
        \ {[kind |-> "assignment", track |-> t, who |-> Owner[t]] :
            t \in Tracks}

\* These facts are hidden from the participant projection in every mode.
OwnerTitleCommentFacts == OwnerFacts \cup TitleFacts \cup CommentFacts

AllFacts == OwnerTitleCommentFacts \cup AnyAssignmentFacts

SafeProjection == IF OpenSchedule THEN AssignmentFacts ELSE {}

FullProjection == OwnerTitleCommentFacts \cup AssignmentFacts

VARIABLES eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
          confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
          bad_stop, roundOpen, projection, presenter, artUploaded, artAtReveal, posts

vars == <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
          confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
          bad_stop, roundOpen, projection, presenter, artUploaded, artAtReveal, posts>>

Init ==
    /\ eventState = "active"
    /\ hostAction = FALSE
    /\ hostCommand = FALSE
    /\ hostEligible = FALSE
    /\ active = {}
    /\ streamSafe = TRUE
    /\ confirmed = FALSE
    /\ planComplete = FALSE
    /\ queueDone = FALSE
    /\ settled = {}
    /\ worked = {}
    /\ stopped = FALSE
    /\ bad_finish = FALSE
    /\ bad_stop = FALSE
    /\ roundOpen = FALSE
    /\ projection = SafeProjection
    /\ presenter = {}
    /\ artUploaded = FALSE
    /\ artAtReveal = FALSE
    /\ posts = <<>>

Pause ==
    /\ eventState = "active"
    /\ eventState' = "paused"
    /\ UNCHANGED <<hostAction, hostCommand, hostEligible, active, streamSafe, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

Resume ==
    /\ eventState = "paused"
    /\ eventState' = "active"
    /\ UNCHANGED <<hostAction, hostCommand, hostEligible, active, streamSafe, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* The host opens and closes rounds. A reveal closes every open round (D-128).
OpenRound ==
    /\ eventState \in {"active", "paused"}
    /\ roundOpen' = TRUE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, artUploaded, artAtReveal, posts>>

CloseRound ==
    /\ eventState \in {"active", "paused"}
    /\ roundOpen' = FALSE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, artUploaded, artAtReveal, posts>>

Claim(t, p) ==
    /\ eventState = "active"
    /\ t \notin settled
    /\ <<t, p>> \notin active
    /\ active' = active \cup {<<t, p>>}
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, streamSafe, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

Resolve(t, p) ==
    /\ eventState \in {"active", "paused"}
    /\ <<t, p>> \in active
    /\ active' = active \ {<<t, p>>}
    /\ worked' = worked \cup {t}
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, streamSafe, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, roundOpen, artUploaded, artAtReveal, posts>>

\* D-124: a track is settled when its last turn is resolved and its custody
\* is final or retired. Claiming an unsettled track makes it a live turn.
Settle(t) ==
    /\ eventState = "active"
    /\ t \in worked
    /\ t \notin settled
    /\ \A p \in Participants : <<t, p>> \notin active
    /\ settled' = settled \cup {t}
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, planComplete, queueDone, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* Rounds: the plan must have every round before the reveal (D-124 keeps this
\* for rounds mode only).
CompletePlan ==
    /\ eventState \in {"active", "paused"}
    /\ ~QueueMode
    /\ ~planComplete
    /\ planComplete' = TRUE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* D-125, D-126: the host can stop a queue, also while the event is paused.
\* It ends new offers, not the event.
StopQueue ==
    /\ QueueMode
    /\ eventState \in {"active", "paused"}
    /\ ~queueDone
    /\ queueDone' = TRUE
    /\ stopped' = TRUE
    /\ bad_stop' = (bad_stop \/ eventState \notin {"active", "paused"})
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, planComplete, settled, bad_finish, projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* D-124: a queue is done when every track is settled and no offer is possible.
\* Only an active event can finish its queue; a paused queue waits.
FinishQueue ==
    /\ QueueMode
    /\ eventState = "active"
    /\ settled = Tracks
    /\ ~queueDone
    /\ queueDone' = TRUE
    /\ stopped' = FALSE
    /\ bad_finish' = (bad_finish \/ eventState /= "active" \/ settled /= Tracks)
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   confirmed, planComplete, settled, bad_stop, projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* D-137: the art post, when the host uploaded one.
ArtPosts == IF artUploaded THEN <<"art">> ELSE <<>>

\* The one gate: no active assignment, and the mode's own finish condition.
ReadyToPublish ==
    /\ active = {}
    /\ (IF QueueMode THEN queueDone ELSE planComplete)

\* D-137: the host can change the album art until the reveal.
UploadArt ==
    /\ eventState /= "revealed"
    /\ artUploaded' = TRUE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                    confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
                    bad_stop, roundOpen, projection, presenter, artAtReveal, posts>>

RemoveArt ==
    /\ eventState /= "revealed"
    /\ artUploaded' = FALSE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                    confirmed, planComplete, queueDone, settled, worked, stopped, bad_finish,
                    bad_stop, roundOpen, projection, presenter, artAtReveal, posts>>

\* The host action is a one-shot command. It is a precondition of the publish.
HostPress ==
    /\ eventState /= "revealed"
    /\ ~hostCommand
    /\ hostAction' = TRUE
    /\ hostCommand' = TRUE
    /\ hostEligible' = ReadyToPublish
    /\ UNCHANGED <<eventState, active, streamSafe, confirmed, planComplete, queueDone,
                   settled, stopped, bad_finish, bad_stop, projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* One atomic publish. It checks the host command, the active assignments, and
\* the mode's finish condition. The command token is consumed.
Publish ==
    /\ eventState \in {"active", "paused"}
    /\ hostCommand
    /\ hostEligible
    /\ ReadyToPublish
    /\ eventState' = "revealed"
    /\ hostCommand' = FALSE
    /\ roundOpen' = FALSE
    /\ projection' = FullProjection
    /\ artAtReveal' = artUploaded
    /\ posts' = posts \o ArtPosts \o <<"album">>
    /\ UNCHANGED <<hostAction, hostEligible, active, streamSafe, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   presenter, worked, artUploaded>>

\* A blocked host press is rejected. It consumes the command and the eligibility
\* snapshot, so a later publish needs a new host press.
Reject ==
    /\ eventState \in {"active", "paused"}
    /\ hostCommand
    /\ (~hostEligible \/ ~ReadyToPublish)
    /\ hostAction' = FALSE
    /\ hostCommand' = FALSE
    /\ hostEligible' = FALSE
    /\ UNCHANGED <<eventState, active, streamSafe, confirmed, planComplete, queueDone,
                   settled, stopped, bad_finish, bad_stop, projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

\* Stream-safe can turn off before or after the publish, after a confirmation.
ConfirmStreamSafeOff ==
    /\ streamSafe
    /\ ~confirmed
    /\ confirmed' = TRUE
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, streamSafe,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, presenter, worked, roundOpen, artUploaded, artAtReveal, posts>>

DisableStreamSafe ==
    /\ streamSafe
    /\ confirmed
    /\ streamSafe' = FALSE
    /\ presenter' = FullProjection
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active, confirmed,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, worked, roundOpen, artUploaded, artAtReveal, posts>>

EnableStreamSafe ==
    /\ ~streamSafe
    /\ streamSafe' = TRUE
    /\ confirmed' = FALSE
    /\ presenter' = {}
    /\ UNCHANGED <<eventState, hostAction, hostCommand, hostEligible, active,
                   planComplete, queueDone, settled, stopped, bad_finish, bad_stop,
                   projection, worked, roundOpen, artUploaded, artAtReveal, posts>>

Next ==
    \/ Pause
    \/ Resume
    \/ OpenRound
    \/ CloseRound
    \/ \E t \in Tracks, p \in Participants : Claim(t, p)
    \/ \E t \in Tracks, p \in Participants : Resolve(t, p)
    \/ \E t \in Tracks : Settle(t)
    \/ CompletePlan
    \/ StopQueue
    \/ FinishQueue
    \/ UploadArt
    \/ RemoveArt
    \/ HostPress
    \/ Publish
    \/ Reject
    \/ ConfirmStreamSafeOff
    \/ DisableStreamSafe
    \/ EnableStreamSafe

Spec == Init /\ [][Next]_vars

NoRevealBeforeHostAction ==
    (eventState = "revealed") => hostAction

NoRevealWithActiveAssignments ==
    (eventState = "revealed") => active = {}

\* D-128: the reveal closes every open round.
PublishedImpliesRoundsClosed ==
    (eventState = "revealed") => ~roundOpen

\* A publish is allowed only after a host press whose eligibility snapshot was
\* true. A blocked press sets the snapshot false and Reject consumes it.
NoBlockedPressPublishes ==
    (eventState = "revealed") => hostEligible

\* D-045: the open schedule can show editor assignments. It never shows seed
\* owners, titles, or comments before the reveal. The hidden schedule shows no
\* assignment facts before the reveal.
NoIdentityBeforeReveal ==
    (eventState /= "revealed") =>
        /\ {f \in projection : f.kind = "owner"} = {}
        /\ {f \in projection : f.kind = "title"} = {}
        /\ {f \in projection : f.kind = "comments"} = {}
        /\ {f \in projection :
              f.kind = "assignment" /\ f.who = Owner[f.track]} = {}
        /\ (~OpenSchedule =>
              {f \in projection : f.kind = "assignment"} = {})

\* Stream-safe is on at Init. It hides every identity and assignment fact while
\* it is on. It can turn off only after the host confirmation.
StreamSafeDefault ==
    /\ (streamSafe => presenter \cap AllFacts = {})
    /\ (~streamSafe => confirmed)

\* Rounds mode publishes only after the plan is complete (D-124).
PublishedImpliesPlanComplete ==
    (eventState = "revealed" /\ ~QueueMode) => planComplete

\* Queue mode publishes only after the queue is stopped or finished (D-124,
\* D-125). A queue has no plan to complete.
PublishedImpliesQueueDone ==
    (eventState = "revealed" /\ QueueMode) => queueDone

\* A finished queue has every track settled. A host stop may leave tracks out.
QueueDoneImpliesStoppedOrSettled ==
    queueDone => (stopped \/ settled = Tracks)

\* D-124: a settled track was worked. Settling a track that no turn resolved
\* would finish the queue with no work done.
SettledWasWorked ==
    settled \subseteq worked

\* D-124: a settled track is final. A settled track is never claimed again.
SettledIsFinal ==
    \A t \in settled, p \in Participants : <<t, p>> \notin active

\* D-124/D-126: only an active event can finish its queue, and the host can
\* stop a queue only in an active or paused event.
NoPausedFinish == ~bad_finish

NoStopOutsidePauseOrActive == ~bad_stop

\* D-137: the art is posted only at the reveal, before the album, and only
\* when the host uploaded it. The art cannot change after the reveal.
ArtBeforeAlbum ==
    \A i, j \in DOMAIN posts :
        (posts[i] = "art" /\ posts[j] = "album") => i < j

ArtPostedOnlyAfterReveal ==
    \A i \in DOMAIN posts : posts[i] = "art" => eventState = "revealed"

ArtPostedImpliesUploaded ==
    \A i \in DOMAIN posts : posts[i] = "art" => artAtReveal

NoArtChangeAfterReveal ==
    (eventState = "revealed") => artUploaded = artAtReveal

PublishedImpliesAlbumPosted ==
    (eventState = "revealed") => (\E i \in DOMAIN posts : posts[i] = "album")

TypeOK ==
    /\ eventState \in EventStates
    /\ hostAction \in BOOLEAN
    /\ hostCommand \in BOOLEAN
    /\ hostEligible \in BOOLEAN
    /\ active \subseteq Tracks \X Participants
    /\ streamSafe \in BOOLEAN
    /\ confirmed \in BOOLEAN
    /\ planComplete \in BOOLEAN
    /\ queueDone \in BOOLEAN
    /\ settled \subseteq Tracks
    /\ worked \subseteq Tracks
    /\ stopped \in BOOLEAN
    /\ bad_finish \in BOOLEAN
    /\ bad_stop \in BOOLEAN
    /\ roundOpen \in BOOLEAN
    /\ projection \subseteq AllFacts
    /\ presenter \subseteq AllFacts
    /\ artUploaded \in BOOLEAN
    /\ artAtReveal \in BOOLEAN
    /\ posts \in Seq({"art", "album"})

Inv ==
    /\ TypeOK
    /\ NoRevealBeforeHostAction
    /\ NoRevealWithActiveAssignments
    /\ PublishedImpliesRoundsClosed
    /\ ArtBeforeAlbum
    /\ ArtPostedOnlyAfterReveal
    /\ ArtPostedImpliesUploaded
    /\ NoArtChangeAfterReveal
    /\ PublishedImpliesAlbumPosted
    /\ NoBlockedPressPublishes
    /\ NoIdentityBeforeReveal
    /\ StreamSafeDefault
    /\ PublishedImpliesPlanComplete
    /\ PublishedImpliesQueueDone
    /\ QueueDoneImpliesStoppedOrSettled
    /\ SettledWasWorked
    /\ SettledIsFinal
    /\ NoPausedFinish
    /\ NoStopOutsidePauseOrActive
=============================================================================
