import { useCallback, useEffect, useRef } from "react";

export function useDebouncedSearch(onSearch: (value: string) => void) {
  const timer = useRef<number | null>(null);
  const callback = useRef(onSearch);
  callback.current = onSearch;
  const cancel = useCallback(() => {
    if (timer.current) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
  }, []);
  useEffect(() => cancel, [cancel]);
  const search = useCallback(
    (value: string) => {
      cancel();
      timer.current = window.setTimeout(() => {
        timer.current = null;
        callback.current(value);
      }, 300);
    },
    [cancel],
  );
  return { search, cancel };
}
