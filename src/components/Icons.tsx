import type { ReactNode } from 'react';

export interface IconProps {
  size?: number;
  className?: string;
  strokeWidth?: number;
}

interface IconShellProps extends IconProps {
  children: ReactNode;
}

function IconShell({ size = 16, className, strokeWidth = 1.65, children }: IconShellProps) {
  const classes = className ? `ui-icon ${className}` : 'ui-icon';
  return (
    <svg
      className={classes}
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
    >
      {children}
    </svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M3.25 8.5 6.5 11.75 12.75 4.75" />
    </IconShell>
  );
}

export function WarningIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M8 2.25 14.25 13.25H1.75Z" />
      <path d="M8 6.25v3.25" />
      <circle cx="8" cy="11.4" r="0.65" fill="currentColor" stroke="none" />
    </IconShell>
  );
}

export function ErrorIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <circle cx="8" cy="8" r="6" />
      <path d="m5.75 5.75 4.5 4.5M10.25 5.75l-4.5 4.5" />
    </IconShell>
  );
}

export function InfoIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <circle cx="8" cy="8" r="6" />
      <path d="M8 7.5v3.5" />
      <circle cx="8" cy="5.25" r="0.65" fill="currentColor" stroke="none" />
    </IconShell>
  );
}

export function SyncIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M2.75 8a5.25 5.25 0 0 1 9.8-2.6" />
      <path d="M12.55 2.75V5.4H9.9" />
      <path d="M13.25 8a5.25 5.25 0 0 1-9.8 2.6" />
      <path d="M3.45 13.25V10.6H6.1" />
    </IconShell>
  );
}

export function FolderIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M2 4.25A1.25 1.25 0 0 1 3.25 3h3l1.5 1.75h5A1.25 1.25 0 0 1 14 6v5.75A1.25 1.25 0 0 1 12.75 13h-9.5A1.25 1.25 0 0 1 2 11.75Z" />
    </IconShell>
  );
}

export function PushIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M8 10.75V2.75" />
      <path d="M4.5 6.25 8 2.75l3.5 3.5" />
      <path d="M3 13.25h10" />
    </IconShell>
  );
}

export function ArrowRightIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M3.25 8h9.5" />
      <path d="m9.25 4.5 3.5 3.5-3.5 3.5" />
    </IconShell>
  );
}

export function CopyIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <rect x="5.5" y="5.5" width="7.75" height="8" rx="1.5" />
      <path d="M10.5 5.5V4A1.5 1.5 0 0 0 9 2.5H4A1.5 1.5 0 0 0 2.5 4v5A1.5 1.5 0 0 0 4 10.5h1.5" />
    </IconShell>
  );
}

export function ExternalLinkIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M9.5 2.75h3.75V6.5" />
      <path d="M13.25 2.75 7.5 8.5" />
      <path d="M11.5 9v3a1.5 1.5 0 0 1-1.5 1.5H4A1.5 1.5 0 0 1 2.5 12V6A1.5 1.5 0 0 1 4 4.5h3" />
    </IconShell>
  );
}

export function GearIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <circle cx="8" cy="8" r="2" />
      <circle cx="8" cy="8" r="4.25" />
      <path d="M8 1.75v2M8 12.25v2M1.75 8h2M12.25 8h2M3.76 3.76 5 5M11 11l1.24 1.24M12.24 3.76 11 5M5 11l-1.24 1.24" />
    </IconShell>
  );
}

export function SparklesIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M6.75 2.25 7.9 5.6 11.25 6.75 7.9 7.9 6.75 11.25 5.6 7.9 2.25 6.75 5.6 5.6Z" />
      <path d="M12.75 2.5v2.5M11.5 3.75H14" />
      <path d="M12.25 10.75v2.75M10.88 12.13h2.75" />
    </IconShell>
  );
}

export function UndoIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M5.5 3.5 2.75 6.25 5.5 9" />
      <path d="M2.75 6.25H9.5a3.5 3.5 0 0 1 0 7H6.5" />
    </IconShell>
  );
}

export function TrashIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M3 4.5h10" />
      <path d="M6 4.5V3.25A1 1 0 0 1 7 2.25h2a1 1 0 0 1 1 1V4.5" />
      <path d="M4.25 4.5l.65 8.15A1.25 1.25 0 0 0 6.15 13.75h3.7a1.25 1.25 0 0 0 1.25-1.1l.65-8.15" />
      <path d="M6.75 7.25v3.75M9.25 7.25v3.75" />
    </IconShell>
  );
}

export function ChevronDownIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="m4 6 4 4 4-4" />
    </IconShell>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="m4.25 4.25 7.5 7.5M11.75 4.25l-7.5 7.5" />
    </IconShell>
  );
}

export function HelpIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <circle cx="8" cy="8" r="6" />
      <path d="M6.25 6.25a1.85 1.85 0 0 1 3.55.65c0 1.25-1.8 1.5-1.8 2.6" />
      <circle cx="8" cy="11.75" r="0.65" fill="currentColor" stroke="none" />
    </IconShell>
  );
}

export function ShieldCheckIcon(props: IconProps) {
  return (
    <IconShell {...props}>
      <path d="M8 2 13 4v3.8c0 3.2-2.1 5.3-5 6.2-2.9-.9-5-3-5-6.2V4Z" />
      <path d="m5.75 8.1 1.55 1.55 3.1-3.3" />
    </IconShell>
  );
}
