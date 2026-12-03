@v1 @reveal
Feature: Reveal and album
  The host triggers the reveal after the release stream.
  The whole server can see the reveal.

  Scenario: The host triggers the reveal
    Given an event whose assignments are all resolved
    When the host finishes the release stream
    And the host presses Reveal
    Then the bot publishes the album and credits to the reveal channel
    And the publish is atomic
    And the bot does not publish a partial reveal

  Scenario: The reveal is refused while work is pending
    Given a turn still needs a decision
    When the host tries to publish the reveal
    Then the app refuses the reveal
    And the app names each blocking turn
    And the app offers "Fix this turn" for each blocking turn
    And the app offers "Review the turns"

  Scenario: A reveal without the host action is refused
    Given an event whose assignments are all resolved
    And the host does not press Reveal
    When the release stream ends
    Then the app does not publish the reveal
    And the app publishes nothing to the reveal channel

  Scenario: Credits show the full history
    Given a track with a seed and three edits
    When the reveal publishes the credits
    Then the credits show the seed owner
    And the credits mark each fill-in turn with "stepped in"
    And the credits show the round for each edit
    And the public reveal post lists each pass in round order with its round label

  Scenario: Comments are published with attribution
    Given comments and questionnaire answers for a track
    When the reveal publishes the track
    Then the comments appear with the contributor names
    And the host can redact an item before publish
    And a redacted item does not appear

  Scenario: Skips show as an anonymous count
    Given a track with a skipped turn
    When the reveal publishes the track
    Then the post counts the skipped turns
    And the post does not name the person who skipped

  Scenario: The album order is secret-shuffled
    Given tracks with different submission times
    When the app builds the album order
    Then the order uses HMAC(track code, event secret)
    And the order does not use submission time

  Scenario: The presenter shows the lineage and the audio
    Given a completed track
    When the host opens the presenter
    Then the presenter shows the version timeline
    And the presenter can play the seed version
    And the presenter can play the final version
    And the presenter shows the credits
    And the presenter hides the names in stream-safe mode

  Scenario: The presenter uses opaque audio URLs
    Given a track with a module seed and a final version
    When the host opens the presenter
    Then the audio control receives an opaque preview URL
    And the UI does not receive file bytes or absolute paths
    And the app caches the rendered preview

  Scenario: The host records a comment before the reveal
    Given a track with no comments
    When the host adds a comment for a participant
    Then the comment appears with the participant name
    And the host can redact the comment
    And a redacted comment does not appear in the presenter

  Scenario: The reveal ZIP names the file and says where it saved it
    Given a completed event
    When the host exports the reveal ZIP
    Then the app saves one ZIP file with the reveal name
    And the app says where it saved the file

  Scenario: The app exports the album package
    Given a completed event
    When the host exports the album
    Then the app writes a ZIP with the final files
    And the ZIP contains the credits, the cover, and a README
    And the app writes a Markdown and HTML runbook
    And the app writes a personal keepsake for each participant

  Scenario: A large export uses the host choice
    Given an album ZIP larger than the attachment limit of the server
    When the host publishes the reveal
    Then the app asks the host for an album link
    And the app refuses the publish without a link
    And the bot posts the link and attaches no ZIP

  Scenario: The schedule is disclosed at the reveal
    Given a hidden schedule
    When the host publishes the Discord reveal
    Then the reveal names the seed owner of each track
    And the reveal names every editor of each track with the round
    And the app publishes the comments

  Scenario: The last holder names the final track
    Given the final holder of a track
    When the final submission is accepted
    Then the bot asks for the final title
    And the app stores the title for the reveal

  Scenario: The previous submitter names the final track when the final holder does not
    Given a final track without a title
    When the final holder does not provide a title
    Then the bot asks the previous submitter for the title with the track code
    And the DM has a "Name the track" button
    And the title command shows one button for each track that waits for a title from that person
    And the app records the fallback in the audit log
    And the host can set the title before the reveal
    And the app keeps the track code until a title is set

  Scenario: The title button opens a form with one field
    Given a final holder who submitted the final edit
    When the participant presses "Name the track"
    Then the bot shows a form with one title field
    When the participant sends the form two times with the same title
    Then the app records one title
    And the bot answers each send once
    And the app refuses the form from another member

  Scenario: An empty or too long title is refused
    Given a participant who sees the title form
    When the participant sends an empty title or a title longer than 80 characters
    Then the app does not record the title
    And the bot refuses with one sentence that names the limit

  Scenario: Each participant gets the reveal and their own credits in a DM
    Given an event whose assignments are all resolved
    And a participant who edited tracks in the event
    When the host presses Reveal
    Then the bot sends that participant one DM
    And the DM states that the reveal is live
    And the DM names each track that the participant edited
    And the DM gives the title of each track that the participant edited
    And the DM names the reveal channel as the place of the album
    And the DM names the seed owner of each track that the participant edited

  Scenario: A second publish sends no second reveal DM
    Given a participant who received the reveal DM
    When the host presses Reveal again
    Then the app refuses the reveal
    And the bot does not send a second reveal DM
    And a restart of the app does not send a second reveal DM

  Scenario: A person who left gets the reveal DM
    Given a participant who left the event before the reveal
    When the host presses Reveal
    Then the bot sends the reveal DM to that person
    And the DM names the tracks that the person edited
    And the bot sends the reveal DM to each participant who stayed

  Scenario: The publish dialog names each untitled track
    Given the album has four tracks with no title
    When the host chooses Publish reveal
    Then the app says how many tracks have no title
    And the app lists each untitled track with a "Name this track" action
    And the app says that each untitled track publishes as an untitled track

  Scenario: The mission reveal and the reveal show use one publish dialog
    Given every round is complete
    And the album has an untitled track
    When the host chooses "Reveal event" in mission control
    Then the app shows the publish dialog
    And the dialog states the anonymity promise once
    And the dialog names the untitled track
    And the publish action publishes the reveal to the reveal channel

  Scenario: The reveal reports the package publish state
    Given the host publishes the reveal
    And the app reloads the reveal package
    When the package is not published
    Then the reveal show does not state that it is published
    And the reveal show names the blockers

  Scenario: The submission receipt has an Add a note button
    Given a participant who submitted an edit
    When the bot sends the submission receipt
    Then the receipt has an "Add a note" button

  Scenario: The note button opens a form with one field
    Given a submission receipt with an "Add a note" button
    When the participant presses the button
    Then the bot opens a form with one note field
    And the field takes at most 300 characters

  Scenario: The note form shows the current note
    Given a participant who added a note to a submitted turn
    When the participant presses "Add a note" again
    Then the note field shows the current note

  Scenario: A note shows at the reveal next to the edit
    Given a participant who saved a note for one edit
    When the host builds the reveal
    Then the reveal shows the note next to that edit
    And the reveal names the participant as the author of the note
    And a second note for the same edit replaces the first

  Scenario: An empty note removes the note
    Given a participant with a saved note
    When the participant sends an empty note
    Then the app removes the note
    And the reveal shows no note for that edit

  Scenario: A note has at most 300 characters
    Given a participant who sends a note of 301 characters
    Then the app refuses the note
    And the app keeps the earlier note

  Scenario: A note cannot change after the reveal
    Given a revealed event
    When a participant sends a note
    Then the app refuses the note

  Scenario: The queue reveal post names no batch
    Given a queue event at the reveal
    When the bot posts the reveal
    Then the post lists the editors of each track in order
    And the post does not name a batch
