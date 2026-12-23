import { cn } from "../lib/utils";

export type PageTab<T extends string> = { value: T; label: string; count?: number };

export function PageTabs<T extends string>({
  tabs,
  value,
  onChange,
  label,
}: {
  tabs: PageTab<T>[];
  value: T;
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div className="page-tabs" role="tablist" aria-label={label}>
      {tabs.map((tab) => (
        <button
          key={tab.value}
          type="button"
          role="tab"
          aria-selected={value === tab.value}
          className={cn("page-tab", value === tab.value && "is-active")}
          onClick={() => onChange(tab.value)}
        >
          {tab.label}
          {tab.count !== null && tab.count !== undefined && (
            <span>{tab.count.toLocaleString("it-IT")}</span>
          )}
        </button>
      ))}
    </div>
  );
}
