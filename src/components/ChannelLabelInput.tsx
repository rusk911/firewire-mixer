import { useEffect, useRef, useState, type CSSProperties } from "react";
import { createPortal } from "react-dom";
import { LABEL_COLORS, resolveLabelColor } from "../labelColors";

const MENU_WIDTH = 176;
const MENU_MAX_HEIGHT = 320;
const MENU_MARGIN = 8;

const COLOR_OPTIONS: readonly { id: string | null; background: string; color: string; name: string }[] = [
  { id: null, background: "#111c18", color: "#d3ddd7", name: "Default" },
  ...LABEL_COLORS.map((preset) => ({ ...preset, name: preset.id })),
];

function computeMenuPosition(anchor: DOMRect, clickX: number, clickY: number): CSSProperties {
  const width = Math.max(MENU_WIDTH, Math.round(anchor.width));
  const left = Math.max(MENU_MARGIN, Math.min(clickX, window.innerWidth - width - MENU_MARGIN));
  const spaceBelow = window.innerHeight - anchor.bottom - MENU_MARGIN;
  const spaceAbove = anchor.top - MENU_MARGIN;
  if (spaceBelow >= Math.min(MENU_MAX_HEIGHT, 220) || spaceBelow >= spaceAbove) {
    const top = Math.max(MENU_MARGIN, Math.min(clickY, window.innerHeight - MENU_MARGIN - 80));
    return {
      left,
      top,
      width,
      maxHeight: Math.min(MENU_MAX_HEIGHT, Math.max(120, window.innerHeight - top - MENU_MARGIN)),
    };
  }
  const bottom = Math.max(MENU_MARGIN, window.innerHeight - anchor.top + 4);
  return {
    left,
    bottom,
    width,
    maxHeight: Math.min(MENU_MAX_HEIGHT, Math.max(120, spaceAbove - 4)),
  };
}

export function ChannelLabelInput({
  value,
  fallback,
  label,
  colorId,
  onSave,
  onColorChange,
  disabled = false,
}: {
  value: string;
  fallback?: string;
  label: string;
  colorId?: string | null;
  onSave: (value: string) => void;
  onColorChange: (colorId: string | null) => void;
  disabled?: boolean;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const editing = useRef(false);
  const cancelled = useRef(false);
  const latestDraft = useRef(value);
  const [draft, setDraft] = useState(value);
  const [menuPosition, setMenuPosition] = useState<CSSProperties | null>(null);
  const [activeIndex, setActiveIndex] = useState(0);

  useEffect(() => {
    if (!editing.current) {
      latestDraft.current = value;
      setDraft(value);
    }
  }, [value]);

  useEffect(() => {
    if (!menuPosition) return;
    const menu = menuRef.current;
    menu?.focus({ preventScroll: true });
    const selected = menu?.querySelector<HTMLButtonElement>('[aria-selected="true"]');
    selected?.scrollIntoView({ block: "nearest" });

    function handlePointerDown(event: PointerEvent) {
      if (menuRef.current?.contains(event.target as Node)) return;
      setMenuPosition(null);
    }
    function handleCloseOnResize() {
      setMenuPosition(null);
    }
    function handleScroll(event: Event) {
      if (menuRef.current?.contains(event.target as Node)) return;
      setMenuPosition(null);
    }

    window.addEventListener("pointerdown", handlePointerDown, true);
    window.addEventListener("resize", handleCloseOnResize);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown, true);
      window.removeEventListener("resize", handleCloseOnResize);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [menuPosition]);

  useEffect(() => {
    if (!menuPosition) return;
    const option = menuRef.current?.querySelectorAll<HTMLButtonElement>('[role="option"]')[activeIndex];
    option?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, menuPosition]);

  const resolvedColor = resolveLabelColor(colorId);
  const labelStyle = resolvedColor
    ? ({
        "--label-bg": resolvedColor.background,
        "--label-fg": resolvedColor.color,
      } as CSSProperties)
    : undefined;
  const previewText = draft.trim() || value;

  function chooseColor(nextColorId: string | null) {
    setMenuPosition(null);
    if (disabled) return;
    if (nextColorId !== (colorId ?? null)) onColorChange(nextColorId);
    inputRef.current?.focus({ preventScroll: true });
  }

  return (
    <>
      <input
        ref={inputRef}
        disabled={disabled}
        className={`strip-label-input${resolvedColor ? " has-label-color" : ""}`}
        style={labelStyle}
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={menuPosition !== null}
        value={draft}
        title={`${value} (right-click to change color)`}
        onFocus={() => {
          editing.current = true;
          cancelled.current = false;
        }}
        onChange={(event) => {
          latestDraft.current = event.currentTarget.value;
          setDraft(latestDraft.current);
        }}
        onBlur={() => {
          editing.current = false;
          const next = cancelled.current ? value : latestDraft.current.trim();
          const resetValue = next || (fallback ?? value);
          latestDraft.current = resetValue;
          setDraft(resetValue);
          if (!cancelled.current && next !== value) onSave(next);
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault();
            event.currentTarget.blur();
          }
          if (event.key === "Escape") {
            event.preventDefault();
            cancelled.current = true;
            event.currentTarget.blur();
          }
        }}
        onContextMenu={(event) => {
          event.preventDefault();
          event.stopPropagation();
          if (disabled) return;
          const anchor = event.currentTarget.getBoundingClientRect();
          const currentIdx = Math.max(
            0,
            COLOR_OPTIONS.findIndex((option) => option.id === (colorId ?? null)),
          );
          setActiveIndex(currentIdx);
          setMenuPosition(computeMenuPosition(anchor, event.clientX, event.clientY));
        }}
      />
      {menuPosition && createPortal(
        <div
          ref={menuRef}
          className="label-color-menu"
          style={menuPosition}
          role="listbox"
          tabIndex={-1}
          aria-label={`Color for ${previewText}`}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.preventDefault();
              setMenuPosition(null);
              inputRef.current?.focus({ preventScroll: true });
            } else if (event.key === "ArrowDown") {
              event.preventDefault();
              setActiveIndex((current) => (current + 1) % COLOR_OPTIONS.length);
            } else if (event.key === "ArrowUp") {
              event.preventDefault();
              setActiveIndex((current) => (current - 1 + COLOR_OPTIONS.length) % COLOR_OPTIONS.length);
            } else if (event.key === "Home") {
              event.preventDefault();
              setActiveIndex(0);
            } else if (event.key === "End") {
              event.preventDefault();
              setActiveIndex(COLOR_OPTIONS.length - 1);
            } else if (event.key === "Enter" || event.key === " ") {
              event.preventDefault();
              const chosen = COLOR_OPTIONS[activeIndex];
              if (chosen) chooseColor(chosen.id);
            }
          }}
          onContextMenu={(event) => event.preventDefault()}
        >
          {COLOR_OPTIONS.map((option, index) => {
            const selected = option.id === (colorId ?? null);
            const active = index === activeIndex;
            return (
              <button
                key={option.id ?? "__default__"}
                type="button"
                role="option"
                aria-selected={selected}
                aria-label={`${previewText} (${option.name})`}
                className={`label-color-option${selected ? " is-selected" : ""}${active ? " is-active" : ""}`}
                style={{ backgroundColor: option.background, color: option.color }}
                onMouseEnter={() => setActiveIndex(index)}
                onClick={() => chooseColor(option.id)}
              >
                <span className="label-color-preview">{previewText}</span>
                {selected && <span className="label-color-check" aria-hidden="true">✓</span>}
              </button>
            );
          })}
        </div>,
        document.body,
      )}
    </>
  );
}
