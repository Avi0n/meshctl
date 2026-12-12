-- The packet each copy of a message is of, by its key: a sender's tries at a
-- direct message go each as a packet of its own, a packet's copies alike.
-- None for the copies kept before.
ALTER TABLE message_route ADD COLUMN packet_key INTEGER;
