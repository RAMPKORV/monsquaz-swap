@v1 @delivery
Feature: Guidance in every state
  Every message and card tells the person what they can do next.

  Scenario: A claim sends one message with the next step
    Given a participant with an open offer
    When the participant claims the offer
    Then the bot sends one message that names the track
    And the message tells the participant to edit the file and send it back
    And the message names the deadline
