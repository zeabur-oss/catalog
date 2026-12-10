---
default: patch
---

# The engine takes fields over where the caller says, deletes by uid and fills inline schemas

A `Request` names the places whose fields the caller takes over from other managers in `take_over`. Only those writes are applied with `force`; the engine never forces any other write. A delete sends only the object's `uid` as its precondition, so a status write between plan and apply no longer fails the delete. The settings of an inline release carry the JSON Schema of its inputs and set `inline`.
