# Add a list entry by its number, and take no list limit from a shared place

Issue 526. A format may give each entry of a list its number (`id_key`, fields schema 1.5.0), so a radio that numbers its
places can add, duplicate and delete an entry by that number. A list whose record several tables name has no own place,
so no table takes its capacity from a shared place. A conversion rule rounds and limits a number to the steps and the range
of its target field.

## What changes

- table-edits: R21.10 (new), R21.9 and R21.7 (modified).
- lossless-documents: R5.19 (new), R5.10, R5.12, R5.15 and R5.18 (modified).
- toypacket has a format with six numbered places for the tests.
