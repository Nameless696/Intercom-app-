ALTER TABLE participant_locations
    DROP CONSTRAINT IF EXISTS participant_locations_accuracy_meters_check;

ALTER TABLE participant_locations
    ADD CONSTRAINT participant_locations_accuracy_meters_check
    CHECK (accuracy_meters BETWEEN 0 AND 5000);
