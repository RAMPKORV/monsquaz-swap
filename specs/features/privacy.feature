@v1 @privacy
Feature: Privacy and data control
  The app collects only what the event needs.
  The host is the data controller for the event.

  Scenario: A participant exports their data
    Given a participant with assignments and files
    When the participant requests an export
    Then the app produces an export with the participant's records
    And the export includes the files the participant submitted
    And the export does not include another participant's private data

  Scenario: A participant deletes their data
    Given a participant who asks for deletion
    When the host processes the deletion
    Then the app removes direct identifiers from the active event
    And the app keeps a hash-only audit record where needed
    And the app reports what it removed

  Scenario: Telemetry is off by default
    Given a new installation
    When the app starts
    Then the app sends no telemetry
    And the app sends no crash report
    And the app records only local logs

  Scenario: Diagnostics are redacted
    Given a host who turned on diagnostic logging
    When the app writes a log line that holds a bot token and a Discord ID
    Then the log line holds no bot token
    And the log line holds no Discord ID
