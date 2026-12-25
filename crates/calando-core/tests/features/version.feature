Feature: Version

  Scenario: Calando reports its version
    When I ask Calando for its version
    Then it answers "0.1.0"
