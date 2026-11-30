@v1 @ops
Feature: Handover sheet
  The host can save every track, round, holder, status, deadline, and file hash.
  An offline copy rebuilds the event.

  Scenario: The host saves the sheet with a committed schedule
    Given an event has five seeds and a committed schedule
    When the host saves the handover sheet
    Then the sheet has one row for each track and exchange round
    And every planned cell names its planned holder
    And the header names the event, the mode, the commitment, the schedule version, and the export time

  @pending
  Scenario: The host saves the sheet during the event
    Given a round is open with a claimed track
    When the holder submits a file
    Then the sheet row names the holder and the status submitted
    And the file hash equals the hash of the delivered file
    And the version count equals the delivered file version

  @pending
  Scenario: A gap and a fill-in are explicit rows
    Given the schedule has an empty cell
    And another person takes a stranded cell
    When the host saves the sheet
    Then the empty cell is a row with the status gap and no holder
    And the stranded cell is a row with a fill-in mark

  Scenario: The sheet uses the same columns in two locales
    Given the host uses two different computer locales
    When the host saves the sheet as a CSV file in each locale
    Then every row uses the same column order
    And every deadline is a UTC time
    And each value is the same in both locales

  Scenario: The printable page has no script
    When the host saves the sheet as a printable page
    Then the page has a print stylesheet
    And the page has no script
    And the page repeats the table header on each printed page
