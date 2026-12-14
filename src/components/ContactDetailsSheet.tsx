import type { ReactNode } from "react";
import { Sheet, SheetContent, SheetDescription, SheetHeader, SheetTitle } from "./ui/sheet";
import type { Contact } from "../types";
import { formatContactKind } from "../features/contactFormat";

const yesNo = (value: boolean) => (value ? "Sì" : "No");

function sections(c: Contact): DetailSection[] {
  return [
    [
      "Contatto",
      [
        ["Email", c.email],
        ["PEC", yesNo(c.is_pec)],
        ["Tipo", formatContactKind(c.contact_kind)],
        ["Sito web", c.website],
      ],
    ],
    [
      "Organizzazione",
      [
        ["Ente", c.organization_name ?? c.denomination],
        ["Persona", c.person_name],
        ["Ruolo", c.role],
        ["Ufficio o gruppo", c.department],
      ],
    ],
    [
      "Categoria",
      [
        ["Categoria", c.category],
        ["Sottocategoria", c.subcategory],
      ],
    ],
    ["Macroarea", [["Macroarea", c.macroarea]]],
    [
      "Zona",
      [
        ["Indirizzo", c.address],
        ["CAP", c.postal_code],
        ["Comune", c.comune],
        ["Provincia", c.provincia],
        ["Regione", c.regione],
        ["Paese", c.paese],
      ],
    ],
  ];
}

export type DetailSection = [string, [string, ReactNode][]];

export function DetailsSheet({
  title,
  description,
  sections,
  onClose,
}: {
  title: string | null;
  description: string;
  sections: DetailSection[];
  onClose: () => void;
}) {
  return (
    <Sheet open={title !== null} onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="contact-details gap-0 overflow-y-auto pb-3 data-[side=right]:sm:max-w-md">
        {title !== null && (
          <>
            <SheetHeader className="p-5 pr-14">
              <SheetTitle className="truncate">{title}</SheetTitle>
              <SheetDescription>{description}</SheetDescription>
            </SheetHeader>
            {sections.map(([heading, rows]) => (
              <section key={heading} className="contact-details-section" aria-label={heading}>
                <h3>{heading}</h3>
                <dl>
                  {rows.map(([label, value]) => (
                    <div key={label}>
                      <dt>{label}</dt>
                      <dd>{value === null || value === undefined || value === "" ? "—" : value}</dd>
                    </div>
                  ))}
                </dl>
              </section>
            ))}
          </>
        )}
      </SheetContent>
    </Sheet>
  );
}

export function ContactDetailsSheet({
  contact,
  onClose,
}: {
  contact: Contact | null;
  onClose: () => void;
}) {
  const description = contact
    ? [contact.subcategory, contact.category].filter(Boolean).join(" · ")
    : "";
  return (
    <DetailsSheet
      title={contact?.email ?? null}
      description={description}
      sections={contact ? sections(contact) : []}
      onClose={onClose}
    />
  );
}
