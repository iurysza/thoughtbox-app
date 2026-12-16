---
description: Canonical domain glossary and conceptual model for Thoughtbox writing, alternatives, overflow, Lens passes, reviews and AI routing.
---

# Thoughtbox domain context

Thoughtbox is a native writing workbench where a single document holds active prose, non-destructive phrasing alternatives, faded text, stashed overflow notes and anchored review feedback. This glossary defines the canonical terms shared across the document model, UI state machines, AI passes and CLI protocol.

## Model

```mermaid
flowchart LR
    Doc["Document"] --> Block["Block"]
    Doc --> Group["Alternative Group"]
    Doc --> Overflow["Overflow"]
    Doc --> Review["Review Item"]

    Block --> Run["Run"]
    Run -.-> Group
    Block -.-> Group

    Review --> Anchor["Review Anchor"]
    Anchor -.-> Block

    Lens["Lens Pass"] --> Proposal["Lens Proposal"]
    Proposal --> Walk["Lens Walk"]
    Proposal -.-> Block
```

## Language

### Document structure

**Document**:
The complete state of one writing piece, consisting of ordered Blocks, Alternative Groups, Overflow text and Review Items. Serializes to readable Markdown with optional overflow and metadata comments.
_Avoid_: File, Buffer, Page state

**Block**:
One logical line or structural unit of a Document (paragraph, heading, quote, list item, code line, table row or blank line) containing ordered Runs and an optional paragraph-level Alternative Group link.
_Avoid_: Node, Element, Visual line

**Run**:
A contiguous span of text inside a Block that shares the same inline marks (bold, italic, underline, inline code, ghost, link href) and optional Word, Phrase or Sentence Alternative Group links.
_Avoid_: Span, Token, Segment (use `Span` only for rendered output projections)

### Alternatives and non-destructive editing

**Alternative Group**:
A named set of Variants for a single Word, Phrase, Sentence or Paragraph in a Document, tracking which Variant is currently active and which Variants came from AI.
_Avoid_: Fork, Branch, Choice list, Suggestion group

**Variant**:
One candidate phrasing stored inside an Alternative Group. Inactive Sentence and Paragraph Variants also retain saved inner Runs so nested Word or Phrase Alternative Groups survive switching away and back.
_Avoid_: Option, Candidate, Revision

**Scope**:
The granularity owned by an Alternative Group: `Word`, `Phrase`, `Sentence` or `Paragraph`. Word and Phrase groups attach to Runs, Sentence groups enclose Runs in a second layer and Paragraph groups attach to a Block.
_Avoid_: Level, Tier, Granularity

**Ghosted Text**:
Inline text marked as faded inside the Document body rather than deleted, so the writer can revive it later or exclude it from clean Markdown export.
_Avoid_: Strikethrough, Soft-deleted text, Hidden text

**Overflow**:
A scratchpad buffer stored alongside the Document body for stashed passages. Moving text between the Document body and Overflow records one atomic undo step.
_Avoid_: Scratchpad, Clipboard, Side notes

**Overflow Landing Preview**:
A display-only splice rendered at the main editor caret while the Overflow drawer is open and focused, showing the exact text that inserting from Overflow will place without mutating the Document or history.
_Avoid_: Ghost text, Inline prediction, Draft insertion

### Lens optical AI passes

**Lens**:
The optical AI inspection workflow (internally named Lab in code symbols) that scans a Document or selection without rewriting the writer's voice.
_Avoid_: AI Editor, Auto-rewriter, Assistant

**Lens Pass**:
A single invocation of Lens over the whole Document or an eligible selection of at least 10 words. Passes fall into three families: `Typos` (proposed fixes), `Trim` (four non-destructive fade strengths from 10% to 50%) and `Marks` (weak, long, convoluted, tone and filler highlights).
_Avoid_: Scan job, Audit, Lint run

**Lens Proposal**:
The set of located suggestions returned by a completed Lens Pass against a specific snapshot of Document text, before or between item-by-item review. Any unrelated edit dismisses the Proposal so offsets never drift.
_Avoid_: Diff, Patch set, Result list

**Lens Walk**:
Step-by-step navigation through a Lens Proposal where the writer acts on one item at a time (ghost or revive for Trim, fix or keep for Typos, dismiss for Marks).
_Avoid_: Wizard, Stepper, Tour

**Cut Decision**:
The per-item state during a Trim pass: `Proposed` (faded and scheduled to ghost), `Ghost` (explicitly confirmed to ghost) or `Revived` (kept in the prose).
_Avoid_: Accept, Reject, Toggle

### Review and CLI integration

**Review Item**:
A non-destructive comment, general document note or in-place replacement suggestion attached to a Document, created either through the `thoughtbox` CLI or loaded from disk. Its status is `Open`, `Applied` or `Resolved`.
_Avoid_: Annotation, Thread, Ticket

**Review Anchor**:
The location binding a paragraph or inline Review Item to a Block via UTF-16 offsets, exact quoted text, an FNV-1a content hash and up to 24 UTF-16 units of surrounding context.
_Avoid_: Range, Pointer, Cursor

**Detached Anchor**:
A Review Anchor whose quoted text no longer exists at a verified location after document edits. It stays visible as detached and re-attaches automatically if the exact quote and context return, such as on undo.
_Avoid_: Broken anchor, Orphaned comment, Stale review

### Window state and input

**Focus Target**:
The single logical surface that currently owns keyboard focus inside a window, such as the main editor, an Alternatives row, the Overflow field, the Review panel, a picker field or the Lens menu.
_Avoid_: Active widget, Focused pane

**Overlay**:
A mutually exclusive modal or popover layer above the canvas (Command Palette, Quick Picker, Shortcuts, Lens Guide, Source/Export, Share, Link or Context Menu) that defines whether global shortcuts pass through or are swallowed.
_Avoid_: Dialog, Popup, Sheet

**Right Drawer**:
The mutually exclusive right-side panel slot shared by Overflow and Review, independent of the left-side Alternatives drawer.
_Avoid_: Right sidebar, Inspector

### AI routing and persistence

**AI Route**:
The resolved execution target for an AI request: `Live` (Cloud provider or Local loopback server) or `Offline` (explicit offline mode, missing key, missing local server or unsafe plaintext address).
_Avoid_: Backend, Client mode

**Local Fallback**:
Automatic runtime routing from Cloud mode to a detected local Ollama or LM Studio loopback server when Cloud has no API key or fails before streaming visible text.
_Avoid_: Offline mode, Backup provider

**Offline Studio**:
The pure, deterministic in-process heuristic engine that produces Lens passes, Alternatives and Review suggestions without network access when no live AI Route is available or when a live pass fails.
_Avoid_: Mock AI, Stub model

**Draft**:
An unsaved recovery copy written asynchronously under the application's Drafts folder so edits survive crashes or refused saves without overwriting the target file.
_Avoid_: Autosave, Backup, Temp file

**Save Refusal**:
A typed persistence outcome (`Changed`, `Missing`, `ReadOnly` or `Untitled`) returned when writing to disk would clobber external changes or violate permissions; edits stay preserved in Drafts.
_Avoid_: Save error, Conflict exception
