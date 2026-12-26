import { useEffect, useState } from "react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "./alert-dialog";

type ConfirmOptions = {
  title: string;
  description?: string;
  actionLabel?: string;
  cancelLabel?: string;
  variant?: "default" | "destructive";
};

type ConfirmState = (ConfirmOptions & { resolve: (value: boolean) => void }) | null;

let notify: ((state: ConfirmState) => void) | null = null;

export function confirmDialog(options: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    notify?.({ ...options, resolve });
  });
}

export function ConfirmDialogHost() {
  const [state, setState] = useState<ConfirmState>(null);
  useEffect(() => {
    notify = (next) => {
      setState(next);
    };
    return () => {
      notify = null;
    };
  }, []);

  function settle(result: boolean) {
    state?.resolve(result);
    setState(null);
  }

  return (
    <AlertDialog
      open={state !== null}
      onOpenChange={(open) => {
        if (!open) settle(false);
      }}
    >
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{state?.title}</AlertDialogTitle>
          {state?.description && (
            <AlertDialogDescription>{state.description}</AlertDialogDescription>
          )}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel onClick={() => settle(false)}>
            {state?.cancelLabel ?? "Annulla"}
          </AlertDialogCancel>
          <AlertDialogAction
            variant={state?.variant === "destructive" ? "destructive" : "default"}
            onClick={() => settle(true)}
          >
            {state?.actionLabel ?? "Conferma"}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
