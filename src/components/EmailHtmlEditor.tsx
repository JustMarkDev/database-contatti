import { useEffect, useRef, useState } from "react";
import EditorModule from "react-simple-code-editor";
import Prism from "prismjs";
import "prismjs/components/prism-markup";
import { formatEmailHtml } from "../api/email";
import { Button } from "./ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

const Editor =
  (EditorModule as unknown as { default?: typeof EditorModule }).default ?? EditorModule;

const HIGHLIGHT = (code: string) => Prism.highlight(code, Prism.languages.markup, "markup");

export function EmailHtmlEditor({
  html,
  onChange,
}: {
  html: string;
  onChange: (html: string) => void;
}) {
  const [value, setValue] = useState(html);
  const [formatting, setFormatting] = useState(false);
  const change = useRef(onChange);
  change.current = onChange;
  const initial = useRef(html);
  const latest = useRef(html);

  useEffect(() => {
    let active = true;
    setFormatting(true);
    formatEmailHtml(initial.current)
      .then(
        (formatted) => {
          if (!active || latest.current !== initial.current || formatted === initial.current) {
            return;
          }
          latest.current = formatted;
          setValue(formatted);
          change.current(formatted);
        },
        () => undefined,
      )
      .finally(() => active && setFormatting(false));
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    if (html === latest.current) return;
    latest.current = html;
    setValue(html);
  }, [html]);

  async function formatNow() {
    const snapshot = latest.current;
    setFormatting(true);
    try {
      const formatted = await formatEmailHtml(snapshot);
      if (formatted !== snapshot && latest.current === snapshot) {
        latest.current = formatted;
        setValue(formatted);
        change.current(formatted);
      }
    } catch {
      return;
    } finally {
      setFormatting(false);
    }
  }

  return (
    <div className="email-code-view">
      <div className="email-code-head">
        <Tooltip>
          <TooltipTrigger
            render={
              <Button
                variant="outline"
                size="sm"
                disabled={formatting}
                onClick={() => void formatNow()}
              >
                {formatting ? "Formatto…" : "Formatta"}
              </Button>
            }
          />
          <TooltipContent>Formatta con oxfmt</TooltipContent>
        </Tooltip>
        <span className="settings-note">HTML</span>
      </div>
      <div className="email-code-editor">
        <Editor
          value={value}
          onValueChange={(next) => {
            latest.current = next;
            setValue(next);
            change.current(next);
          }}
          highlight={HIGHLIGHT}
          padding={16}
          autoFocus
          className="email-code-surface"
          textareaId="email-code-input"
          textareaClassName="email-code-textarea"
          preClassName="email-code-pre"
          aria-label="Codice HTML"
          role="group"
          style={{
            fontFamily: "var(--font-code)",
            fontSize: 12,
            lineHeight: 1.6,
            minHeight: "min(62vh, 680px)",
            tabSize: 2,
          }}
        />
      </div>
    </div>
  );
}
