import {
  Fragment,
  useEffect,
  useId,
  useImperativeHandle,
  useLayoutEffect,
  useRef,
  useState,
  type HTMLAttributes,
  type Ref,
} from "react";
import { autoUpdate, flip, FloatingPortal, offset, shift, useFloating } from "@floating-ui/react";
import { EditorState, Plugin, PluginKey, TextSelection } from "prosemirror-state";
import { Decoration, DecorationSet, EditorView } from "prosemirror-view";
import { history, undo, redo } from "prosemirror-history";
import { keymap } from "prosemirror-keymap";
import { baseKeymap } from "prosemirror-commands";
import { Bold, Code, EyeOff, Italic, SquareCode, TextQuote, Underline } from "lucide-react";
import { splitsLink, type FormatStyle } from "./formatting.ts";
import { Strikethrough } from "../../../../shared/message-icons.ts";
import { emojiSegments } from "./emoji.ts";
import { emojiName } from "./reactors.ts";
import { appleKeyboard } from "../spaces/shortcuts.ts";
import { draftMentionSegments, type MentionCandidate } from "./mentions.ts";
import { linkSegments } from "./links.ts";
import {
  composerDocument,
  composerSource,
  displayedOffset,
  formatComposer,
  normalizeComposer,
  sourceOffset,
} from "./rich-text.ts";

function sameMentionCandidates(a?: MentionCandidate[], b?: MentionCandidate[]) {
  if (a === b) return true;
  if (!a?.length && !b?.length) return true;
  if (!a || !b || a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i].id !== b[i].id || a[i].username !== b[i].username || a[i].displayName !== b[i].displayName) return false;
  }
  return true;
}

/** Whether the caret sits inside a formatted code block or an unclosed ``` fence. */
function inCodeBlock(editor: EditorView): boolean {
  const { state } = editor;
  const { from, $from } = state.selection;
  const mark = state.schema.marks.codeBlock;
  const activeMarks = state.storedMarks ?? $from.marks();
  if (activeMarks.some((item) => item.type === mark)) return true;
  const before = state.doc.textBetween(0, from, "\n", "\n");
  let fences = 0;
  for (const line of before.split("\n")) {
    if (line.startsWith("```")) fences++;
  }
  return fences % 2 === 1;
}

/** Source offsets let emoji/mention insertion keep using the stored draft format. */
export interface ComposerInput extends HTMLDivElement {
  readonly value: string;
  readonly selectionStart: number;
  readonly selectionEnd: number;
  readonly disabled: boolean;
  setSelectionRange(start: number, end: number): void;
  replaceText(start: number, end: number, text: string): boolean;
}

type Props = Omit<HTMLAttributes<HTMLDivElement>, "onChange" | "onSelect"> & {
  ref?: Ref<ComposerInput>;
  value: string;
  disabled?: boolean;
  readOnly?: boolean;
  rows?: number;
  placeholder?: string;
  people?: MentionCandidate[];
  specialMentions?: boolean;
  onValueChange: (value: string, input: ComposerInput) => void;
  onSelect?: (event: { currentTarget: ComposerInput }) => void;
};

/** A real rich-text editing surface; Markdown exists only at the draft boundary. */
export default function MentionTextarea({
  ref,
  value,
  disabled,
  readOnly,
  rows = 1,
  placeholder,
  people,
  specialMentions = false,
  onValueChange,
  onSelect,
  ...props
}: Props) {
  const input = useRef<ComposerInput>(null);
  const view = useRef<EditorView>(undefined);
  const current = useRef({ value, disabled, readOnly, people, specialMentions, onValueChange, onSelect });
  current.current = { value, disabled, readOnly, people, specialMentions, onValueChange, onSelect };
  const source = useRef(value);
  useImperativeHandle(ref, () => input.current!, []);
  const [selection, setSelection] = useState(false);
  const [, renderSelection] = useState(0);
  const formatOpen = selection && !disabled && !readOnly && value.length > 0;
  const [formatMounted, setFormatMounted] = useState(false);
  const formatExitTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const formatToolbarCache = useRef<{
    doc: EditorState["doc"];
    from: number;
    to: number;
    entries: Record<FormatStyle, { pressed: boolean; allowed: boolean }>;
  }>(undefined);
  const formatting = useFloating({
    open: formatOpen,
    placement: "top",
    strategy: "fixed",
    middleware: [offset(8), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  useEffect(() => {
    clearTimeout(formatExitTimer.current);
    if (formatOpen) {
      setFormatMounted(true);
      return;
    }
    if (!formatMounted) return;
    if (typeof window !== "undefined" && window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) {
      setFormatMounted(false);
      return;
    }
    formatExitTimer.current = setTimeout(() => setFormatMounted(false), 140);
    return () => clearTimeout(formatExitTimer.current);
  }, [formatOpen, formatMounted]);
  const trackSelection = () => {
    const editor = view.current;
    if (!editor || editor.composing) return;
    const hasSelection = !editor.state.selection.empty && editor.hasFocus();
    setSelection(hasSelection);
    current.current.onSelect?.({ currentTarget: input.current! });
    if (!hasSelection) return;
    renderSelection((revision) => revision + 1);
    formatting.refs.setPositionReference({
      contextElement: input.current!,
      getBoundingClientRect: () => {
        const { from, to } = editor.state.selection;
        const start = editor.coordsAtPos(from);
        const end = editor.coordsAtPos(to);
        const bounds = editor.dom.getBoundingClientRect();
        return new DOMRect(
          Math.max(bounds.left, Math.min(start.left, bounds.right)),
          Math.max(bounds.top, start.top),
          Math.max(0, end.right - start.left),
          start.bottom - start.top,
        );
      },
    });
  };
  const track = useRef(trackSelection);
  track.current = trackSelection;
  const format = (style: FormatStyle) => {
    const editor = view.current;
    if (!editor || editor.composing || disabled || readOnly) return;
    editor.focus();
    formatComposer(style)(editor.state, editor.dispatch);
    track.current();
  };

  const [name, setName] = useState<string>();
  const tooltipId = useId();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const generation = useRef(0);
  const emojiTarget = useRef<HTMLElement | null>(null);
  const press = useRef<{ x: number; y: number } | undefined>(undefined);
  const close = () => {
    clearTimeout(timer.current);
    emojiTarget.current = null;
    generation.current++;
    setName(undefined);
  };
  const tooltip = useFloating({
    open: !!name,
    placement: "top",
    strategy: "fixed",
    middleware: [offset(6), flip(), shift({ padding: 12 })],
    whileElementsMounted: autoUpdate,
  });
  const inspect = (target: HTMLElement, delay: number) => {
    const emoji = target.closest<HTMLElement>("[data-emoji]");
    if (emoji === emojiTarget.current) return;
    close();
    if (!emoji) return;
    emojiTarget.current = emoji;
    const request = generation.current;
    timer.current = setTimeout(() => {
      void emojiName(emoji.textContent ?? "").then((label) => {
        if (generation.current !== request) return;
        tooltip.refs.setPositionReference(emoji);
        setName(label);
      });
    }, delay);
  };
  useEffect(() => {
    close();
    return () => {
      clearTimeout(timer.current);
      generation.current++;
    };
  }, [value]);

  const decorationsKeyRef = useRef<PluginKey<DecorationSet> | null>(null);
  if (!decorationsKeyRef.current)
    decorationsKeyRef.current = new PluginKey<DecorationSet>("caper-composer-decorations");
  const decorationsKey = decorationsKeyRef.current;
  const editableInitialized = useRef(false);
  const mentionsInitialized = useRef(false);

  useLayoutEffect(() => {
    const field = input.current!;
    const buildDecorations = (doc: EditorState["doc"]) => {
      const text = doc.textContent;
      if (!text) return DecorationSet.empty;
      const decorations: Decoration[] = [];
      let position = 0;
      const mentionSegments = text.includes("@")
        ? draftMentionSegments(text, current.current.people, current.current.specialMentions)
        : [{ text, mention: false as const }];
      for (const segment of mentionSegments) {
        if (segment.mention)
          decorations.push(
            Decoration.inline(position, position + segment.text.length, { class: "chat-draft-mention" }),
          );
        if (segment.text.includes(".") || segment.text.includes("://")) {
          for (const part of linkSegments(segment.text)) {
            if (part.href) {
              decorations.push(
                Decoration.inline(position, position + part.text.length, {
                  class: "chat-draft-link",
                  spellcheck: "false",
                }),
                // Reserve decorative icon space on the first character, without
                // adding a document position, clipboard character or keyboard stop.
                Decoration.inline(position, position + Array.from(part.text)[0].length, { class: "chat-link-start" }),
              );
            }
            position += part.text.length;
          }
        } else {
          position += segment.text.length;
        }
      }
      position = 0;
      for (const part of emojiSegments(text)) {
        if (part.emoji)
          decorations.push(Decoration.inline(position, position + part.text.length, { "data-emoji": "" }));
        position += part.text.length;
      }
      return decorations.length > 0 ? DecorationSet.create(doc, decorations) : DecorationSet.empty;
    };
    const decorationPlugin = new Plugin<DecorationSet>({
      key: decorationsKey,
      state: {
        init: (_config, state) => buildDecorations(state.doc),
        apply: (tr, prev, _oldState, newState) =>
          tr.docChanged || tr.getMeta(decorationsKey) ? buildDecorations(newState.doc) : prev,
      },
      props: {
        decorations: (state) => decorationsKey.getState(state),
      },
    });
    const plugins = () => [
      decorationPlugin,
      history(),
      keymap({
        "Mod-z": undo,
        "Shift-Mod-z": redo,
        "Mod-y": redo,
        Enter: (state, dispatch) => {
          dispatch?.(state.tr.insertText("\n"));
          return true;
        },
        "Shift-Enter": (state, dispatch) => {
          dispatch?.(state.tr.insertText("\n"));
          return true;
        },
      }),
      keymap(baseKeymap),
    ];
    const editor = new EditorView(
      { mount: field },
      {
        state: EditorState.create({ doc: composerDocument(source.current), plugins: plugins() }),
        editable: () => !current.current.disabled && !current.current.readOnly,
        // ProseMirror prevents every Escape's default, and the dialogs, menus and
        // thread around a composer skip a prevented Escape as already handled.
        // No composer binds Escape, so leave it to them.
        handleDOMEvents: { keydown: (_view, event) => event.key === "Escape" },
        dispatchTransaction(transaction) {
          if (transaction.docChanged && !editor.composing) normalizeComposer(transaction);
          editor.updateState(editor.state.apply(transaction));
          if (transaction.docChanged) {
            source.current = composerSource(editor.state.doc);
            current.current.onValueChange(source.current, field);
          }
          if (!transaction.getMeta(decorationsKey) || transaction.docChanged || transaction.selectionSet) {
            track.current();
          }
        },
        handlePaste(editor, event) {
          // Never import arbitrary HTML, remote images or a pasted link's hidden href.
          // Native file attachment handling runs in the React capture handler first.
          const text = event.clipboardData?.getData("text/plain");
          if (text === undefined) return false;
          editor.dispatch(editor.state.tr.insertText(text.replace(/\r\n?/g, "\n")).setMeta("paste", true));
          return true;
        },
        handleDrop(editor, event) {
          if (event.dataTransfer?.files.length) return true;
          const text = event.dataTransfer?.getData("text/plain");
          if (!text) return true;
          const position = editor.posAtCoords({ left: event.clientX, top: event.clientY });
          if (position) editor.dispatch(editor.state.tr.insertText(text, position.pos));
          return true;
        },
      },
    );
    view.current = editor;
    Object.defineProperties(field, {
      value: { configurable: true, get: () => source.current },
      disabled: { configurable: true, get: () => !!current.current.disabled },
      // React restores focus using these native-style setters when an overlay closes.
      selectionStart: {
        configurable: true,
        get: () => sourceOffset(source.current, editor.state.selection.from),
        set: (start: number) => field.setSelectionRange(start, Math.max(start, field.selectionEnd)),
      },
      selectionEnd: {
        configurable: true,
        get: () => sourceOffset(source.current, editor.state.selection.to, !editor.state.selection.empty),
        set: (end: number) => field.setSelectionRange(Math.min(field.selectionStart, end), end),
      },
    });
    field.setSelectionRange = (start, end) => {
      editor.dispatch(
        editor.state.tr.setSelection(
          TextSelection.create(
            editor.state.doc,
            displayedOffset(source.current, start),
            displayedOffset(source.current, end),
          ),
        ),
      );
    };
    field.replaceText = (start, end, text) => {
      if (!editor.editable || editor.composing) return false;
      const change = normalizeComposer(
        editor.state.tr
          .setSelection(
            TextSelection.create(
              editor.state.doc,
              displayedOffset(source.current, start),
              displayedOffset(source.current, end),
            ),
          )
          .insertText(text),
      );
      if (Array.from(composerSource(change.doc)).length > 4000) return false;
      editor.dispatch(change);
      editor.focus();
      return true;
    };
    return () => {
      editor.destroy();
      view.current = undefined;
    };
  }, [decorationsKey]);

  useLayoutEffect(() => {
    const editor = view.current;
    if (!editor || value === source.current || editor.composing) return;
    const doc = composerDocument(value);
    source.current = value;
    if (!value) {
      // A sent/discarded draft must not be resurrected by undo in the next message.
      editor.updateState(EditorState.create({ doc, plugins: editor.state.plugins }));
    } else {
      editor.dispatch(editor.state.tr.replaceWith(0, editor.state.doc.content.size, doc.content));
    }
  }, [value]);

  useLayoutEffect(() => {
    if (!editableInitialized.current) {
      editableInitialized.current = true;
      return;
    }
    view.current?.setProps({ editable: () => !disabled && !readOnly });
  }, [disabled, readOnly]);

  const lastDecorations = useRef<{ people?: MentionCandidate[]; specialMentions: boolean }>({
    people,
    specialMentions,
  });
  useLayoutEffect(() => {
    if (!mentionsInitialized.current) {
      mentionsInitialized.current = true;
      return;
    }
    const prev = lastDecorations.current;
    if (prev.specialMentions === specialMentions && sameMentionCandidates(prev.people, people)) return;
    lastDecorations.current = { people, specialMentions };
    const editor = view.current;
    if (!editor || !editor.state.doc.textContent.includes("@")) return;
    editor.updateState(editor.state.apply(editor.state.tr.setMeta(decorationsKey, true)));
  }, [people, specialMentions, decorationsKey]);

  const hasAutocomplete = props["aria-autocomplete"] === "list";

  return (
    <div className="chat-mention-input" data-disabled={disabled || undefined}>
      <div
        {...props}
        ref={input}
        className={`chat-rich-input ${props.className ?? ""}`}
        role="textbox"
        aria-expanded={hasAutocomplete ? Boolean(props["aria-controls"]) : undefined}
        aria-multiline="true"
        aria-disabled={disabled || undefined}
        aria-readonly={readOnly || undefined}
        aria-label={props["aria-label"] || placeholder || "Message"}
        aria-keyshortcuts="Control+B Meta+B Control+I Meta+I Control+U Meta+U Control+E Meta+E Control+Shift+X Meta+Shift+X Control+Shift+C Meta+Shift+C Control+Shift+> Meta+Shift+>"
        aria-description={
          props["aria-description"] ??
          "Select text to format it. Control or Command B for bold, I for italic, U for underline, E for inline code, Shift+X for strikethrough, Shift+C for code block, Shift+> for quote. Formatting cannot split a link."
        }
        aria-describedby={
          name ? [props["aria-describedby"], tooltipId].filter(Boolean).join(" ") : props["aria-describedby"]
        }
        data-placeholder={placeholder}
        data-empty={!value || undefined}
        style={{ ...props.style, minHeight: rows > 1 ? `${rows * 1.4 + 1.25}em` : undefined }}
        tabIndex={disabled ? -1 : 0}
        onKeyDownCapture={(event) => {
          close();
          const editor = view.current;
          if (!event.nativeEvent.isComposing && !event.altKey && (event.metaKey || event.ctrlKey)) {
            const key = event.key.toLowerCase();
            if (!event.shiftKey) {
              const style = ({ b: "bold", i: "italic", u: "underline", e: "code" } as const)[
                key as "b" | "i" | "u" | "e"
              ];
              if (style) {
                event.preventDefault();
                format(style);
                return;
              }
            } else {
              const style =
                key === "x"
                  ? "strikethrough"
                  : key === "c"
                    ? "codeBlock"
                    : key === ">" || key === "."
                      ? "quote"
                      : undefined;
              if (style) {
                event.preventDefault();
                format(style);
                return;
              }
            }
          }
          if (editor && !event.nativeEvent.isComposing && !event.altKey && !event.metaKey && !event.ctrlKey) {
            if (event.key === "Enter" && !event.shiftKey && inCodeBlock(editor)) {
              const { from } = editor.state.selection;
              const before = editor.state.doc.textBetween(0, from, "\n", "\n");
              const currentLine = before.slice(before.lastIndexOf("\n") + 1);
              // Closing fence on its own line: let Enter fall through to submit.
              if (currentLine.trim() !== "```") {
                event.preventDefault();
                editor.dispatch(editor.state.tr.insertText("\n"));
                return;
              }
            }
            if (event.key === "Tab" && inCodeBlock(editor)) {
              event.preventDefault();
              const { from, to } = editor.state.selection;
              if (!event.shiftKey) {
                editor.dispatch(editor.state.tr.insertText("  ", from, to));
              } else {
                const before = editor.state.doc.textBetween(0, from, "\n", "\n");
                const lineStartOffset = before.lastIndexOf("\n") + 1;
                const lineStartPos = from - (before.length - lineStartOffset);
                const leading = editor.state.doc.textBetween(
                  lineStartPos,
                  Math.min(lineStartPos + 2, editor.state.doc.content.size),
                  "\n",
                  "\n",
                );
                const remove = leading.startsWith("  ") ? 2 : leading.startsWith(" ") ? 1 : 0;
                if (remove > 0) editor.dispatch(editor.state.tr.delete(lineStartPos, lineStartPos + remove));
              }
              return;
            }
          }
          if (selection && event.key === "Escape") {
            event.preventDefault();
            setSelection(false);
            return;
          }
          props.onKeyDown?.(event);
        }}
        onKeyDown={undefined}
        onPasteCapture={props.onPaste}
        onPaste={undefined}
        onCompositionStart={(event) => {
          setSelection(false);
          props.onCompositionStart?.(event);
        }}
        onCompositionEnd={(event) => {
          props.onCompositionEnd?.(event);
          requestAnimationFrame(() => {
            const editor = view.current;
            if (!editor || editor.composing) return;
            const transaction = normalizeComposer(editor.state.tr);
            if (transaction.docChanged) editor.dispatch(transaction);
            track.current();
          });
        }}
        onBlur={(event) => {
          close();
          if (!formatting.refs.floating.current?.contains(event.relatedTarget)) setSelection(false);
          props.onBlur?.(event);
        }}
        onPointerMove={(event) => {
          if (event.pointerType === "mouse" && !event.buttons) inspect(event.target as HTMLElement, 400);
          else if (press.current && Math.hypot(event.clientX - press.current.x, event.clientY - press.current.y) > 10)
            close();
          props.onPointerMove?.(event);
        }}
        onPointerDown={(event) => {
          close();
          press.current = undefined;
          if (event.pointerType !== "mouse" && event.isPrimary) {
            press.current = { x: event.clientX, y: event.clientY };
            inspect(event.target as HTMLElement, 500);
          }
          props.onPointerDown?.(event);
        }}
        onPointerUp={(event) => {
          if (press.current) {
            clearTimeout(timer.current);
            if (name) timer.current = setTimeout(close, 1500);
            else close();
            press.current = undefined;
          }
          props.onPointerUp?.(event);
        }}
        onPointerCancel={(event) => {
          close();
          press.current = undefined;
          props.onPointerCancel?.(event);
        }}
        onPointerLeave={(event) => {
          close();
          props.onPointerLeave?.(event);
        }}
        onScroll={(event) => {
          close();
          formatting.update();
          props.onScroll?.(event);
        }}
      />
      {(formatOpen || formatMounted) && view.current && (
        <FloatingPortal root={input.current?.closest<HTMLElement>("dialog, [role='dialog'], .live-scene") ?? undefined}>
          {(() => {
            const formatState = formatOpen ? (formatting.isPositioned ? "open" : "measuring") : "closing";
            const closing = formatState === "closing";
            const state = view.current.state;
            const styles = [
              ["bold", "Bold", Bold, "B"],
              ["italic", "Italic", Italic, "I"],
              ["underline", "Underline", Underline, "U"],
              ["strikethrough", "Strikethrough", Strikethrough, "Shift+X"],
              ["code", "Inline code", Code, "E"],
              ["quote", "Quote", TextQuote, "Shift+>"],
              ["codeBlock", "Code block", SquareCode, "Shift+C"],
              ["spoiler", "Spoiler", EyeOff, undefined],
            ] as const;
            let entries = formatToolbarCache.current?.entries;
            if (!closing) {
              const { from, to } = state.selection;
              const cached = formatToolbarCache.current;
              if (!cached || cached.doc !== state.doc || cached.from !== from || cached.to !== to) {
                const blockedByLink = from === to || splitsLink(state.doc.textContent, from, to);
                const computed = {} as Record<FormatStyle, { pressed: boolean; allowed: boolean }>;
                for (const [style] of styles) {
                  computed[style] = {
                    allowed: blockedByLink ? false : formatComposer(style)(state),
                    pressed: state.doc.rangeHasMark(from, to, state.schema.marks[style]),
                  };
                }
                formatToolbarCache.current = { doc: state.doc, from, to, entries: computed };
                entries = computed;
              }
            }
            return (
              <div
                ref={formatting.refs.setFloating}
                style={formatting.floatingStyles}
                className="chat-format-toolbar"
                data-state={formatState}
                data-placement={formatting.placement}
                role="group"
                aria-label="Message formatting"
                aria-hidden={closing || undefined}
                onPointerDown={(event) => event.preventDefault()}
                onBlur={(event) => {
                  if (!event.currentTarget.contains(event.relatedTarget) && event.relatedTarget !== input.current)
                    setSelection(false);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Escape") {
                    event.preventDefault();
                    input.current?.focus();
                    setSelection(false);
                  }
                }}
              >
                {styles.map(([style, label, Icon, shortcut]) => {
                  const allowed = entries?.[style]?.allowed ?? true;
                  const pressed = entries?.[style]?.pressed ?? false;
                  return (
                    <Fragment key={style}>
                      {style === "quote" && <span className="chat-format-divider" aria-hidden="true" />}
                      <button
                        type="button"
                        aria-label={label}
                        aria-pressed={pressed}
                        tabIndex={closing ? -1 : undefined}
                        title={
                          !allowed
                            ? "This selection cannot be formatted without changing its text or link"
                            : shortcut
                              ? `${label} (${appleKeyboard ? "⌘" : "Ctrl+"}${appleKeyboard ? shortcut.replace("Shift+", "⇧") : shortcut})`
                              : label
                        }
                        disabled={!allowed}
                        onClick={() => {
                          if (!closing) format(style);
                        }}
                      >
                        <Icon size={17} aria-hidden="true" />
                      </button>
                    </Fragment>
                  );
                })}
              </div>
            );
          })()}
        </FloatingPortal>
      )}
      {name && (
        <FloatingPortal root={input.current?.closest<HTMLElement>(".live-scene") ?? undefined}>
          <div
            ref={tooltip.refs.setFloating}
            style={tooltip.floatingStyles}
            className="chat-emoji-tooltip"
            role="tooltip"
            id={tooltipId}
          >
            :{name}:
          </div>
        </FloatingPortal>
      )}
    </div>
  );
}
