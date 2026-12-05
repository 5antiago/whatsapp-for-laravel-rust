# Changelog

## 0.2.0

- Send images, video, audio and voice, documents, stickers, locations, contacts, reactions, reply buttons, lists, and location requests.
- Upload, retrieve, download, and delete media using the selected phone. Downloads enforce byte limits, verify available checksums, and preserve existing destination files.
- Configure multiple business phones with separate tokens, Graph versions, and timeouts. Resolve the receiving phone directly from a verified event.
- Receive rich messages and interactive replies through the existing `MessageReceived` event. Unknown webhook items retain raw payloads.
- Test rich sends and media with Laravel HTTP fakes. The chatbot example handles buttons, documents, audio, and location.
- Enable `media` by default. See the [upgrade guide](README.md#upgrade-from-01) for the listener and reply behavior changes.

## 0.1.0

- Register a Laravel provider with a typed configuration section and a default client.
- Send text and approved templates, reply to messages, and submit read receipts.
- Verify signed webhook batches and dispatch native Laravel events for messages and statuses.
- Use independent account clients and application-scoped test fakes.
