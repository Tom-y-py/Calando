Feature: Recent searches

  Step 4.2, as in docs/design.md section 5: the last 10 searches, stored only
  on this PC in the library database, newest first. The window tells the core
  which searches to remember. A search is stored trimmed; one that folds to the
  same words as a stored one (case and Latin accents ignored, as in search)
  replaces it at the top, with the newest spelling. A blank search is not
  stored. The core sends a Recent searches event with the whole list after
  each change, and at start when there are any.

  Background:
    Given the music folder is the messy test library
    And the scan has finished

  Rule: The last 10 searches are kept, newest first, without duplicates

    Scenario: Searches are kept newest first
      When I send Remember search for "davis", "bjork", "kino"
      Then a Recent searches event lists "kino", "bjork", "davis"

    Scenario: Only 10 are kept
      When I send Remember search for "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9", "s10", "s11"
      Then a Recent searches event lists "s11", "s10", "s9", "s8", "s7", "s6", "s5", "s4", "s3", "s2"

    Scenario: A search made again moves to the top, once, in its newest spelling
      When I send Remember search for "björk", "davis", " Bjork "
      Then a Recent searches event lists "Bjork", "davis"

    Scenario: A blank search is not stored
      When I send Remember search for "davis", "   "
      Then a Recent searches event lists "davis"
      And no other Recent searches event arrives within 1 s

  Rule: The list is stored

    Scenario: Recent searches survive a restart
      When I send Remember search for "davis", "bjork"
      And the core is restarted
      Then a Recent searches event lists "bjork", "davis"

    Scenario: One search is removed
      When I send Remember search for "davis", "bjork", "kino"
      And I send Forget search for "bjork"
      Then a Recent searches event lists "kino", "davis"
      When the core is restarted
      Then a Recent searches event lists "kino", "davis"

    Scenario: Clear empties the list
      When I send Remember search for "davis", "bjork"
      And I send Clear searches
      Then a Recent searches event lists nothing
      When the core is restarted
      Then no Recent searches event arrives within 1 s
