import { Button, Dialog } from "glisse";
import { AlertTriangle, Trash2 } from "lucide-react";

export function ConfirmDialog({
  open,
  title,
  description,
  confirmLabel,
  busyLabel,
  cancelLabel,
  busy,
  lang,
  onConfirm,
  onClose,
}: {
  open: boolean;
  title: string;
  description: string;
  confirmLabel: string;
  busyLabel: string;
  cancelLabel: string;
  busy: boolean;
  lang: "fa" | "en";
  onConfirm: () => void;
  onClose: () => void;
}) {
  if (!open) return null;

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next && !busy) onClose();
      }}
      title={open ? title : undefined}
      description={open ? description : undefined}
      dismissible={!busy}
      dir={lang === "fa" ? "rtl" : "ltr"}
      className="confirm-dialog"
      actions={
        open ? (
          <>
          <Button onClick={onClose} disabled={busy}>
            {cancelLabel}
          </Button>
          <Button
            variant="filled"
            destructive
            loading={busy}
            icon={<Trash2 />}
            onClick={onConfirm}
          >
            {busy ? busyLabel : confirmLabel}
          </Button>
          </>
        ) : undefined
      }
    >
      {open ? (
        <div className="confirm-dialog__icon" aria-hidden="true">
          <AlertTriangle size={21} />
        </div>
      ) : null}
    </Dialog>
  );
}
