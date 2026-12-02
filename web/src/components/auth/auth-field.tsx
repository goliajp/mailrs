import { Eye, EyeOff } from 'lucide-react'
import { useId, useState } from 'react'

import { ActionButton, TextField } from '@/components/ui/form-controls'
import { either, useT } from '@/i18n'

type AuthFieldProps = {
  autoComplete?: string
  autoFocus?: boolean
  helperText?: string
  id?: string
  inputMode?: 'numeric' | 'text'
  invalid?: boolean
  invalidMessage?: string
  label: string
  onChange: (value: string) => void
  passwordToggle?: boolean
  placeholder?: string
  required?: boolean
  type?: 'email' | 'password' | 'text'
  value: string
}

export function AuthField({
  autoComplete,
  autoFocus,
  helperText,
  id: idProp,
  inputMode,
  invalid,
  invalidMessage,
  label,
  onChange,
  passwordToggle,
  placeholder,
  required,
  type = 'text',
  value,
}: AuthFieldProps) {
  const t = useT()
  const generatedId = useId()
  const id = idProp ?? generatedId
  const helperId = `${id}-helper`
  const errorId = `${id}-error`
  const [revealed, setRevealed] = useState(false)
  const effectiveType = passwordToggle && revealed ? 'text' : type

  const describedBy = [invalid && invalidMessage ? errorId : null, helperText ? helperId : null]
    .filter(Boolean)
    .join(' ')

  return (
    <div className="space-y-1.5">
      <label className="text-fg-secondary block text-xs font-medium" htmlFor={id}>
        {label}
      </label>
      <div className={passwordToggle ? 'relative' : undefined}>
        <TextField
          aria-describedby={describedBy || undefined}
          aria-invalid={invalid || undefined}
          autoCapitalize={autoComplete === 'one-time-code' ? 'none' : undefined}
          autoComplete={autoComplete}
          autoFocus={autoFocus}
          className={passwordToggle ? 'w-full pr-10' : 'w-full'}
          id={id}
          inputMode={inputMode}
          onChange={(e) => onChange(e.target.value)}
          placeholder={placeholder}
          required={required}
          spellCheck={autoComplete === 'one-time-code' ? false : undefined}
          type={effectiveType}
          value={value}
        />
        {passwordToggle && (
          <ActionButton
            aria-label={t(either(revealed, 'auth.hidePassword', 'auth.showPassword'))}
            className="auth-password-toggle absolute top-1/2 right-2 -translate-y-1/2"
            onClick={() => setRevealed((v) => !v)}
            type="button"
            variant="icon"
          >
            {revealed ? <EyeOff className="h-4 w-4" /> : <Eye className="h-4 w-4" />}
          </ActionButton>
        )}
      </div>
      {invalid && invalidMessage && (
        <p className="text-danger text-xs" id={errorId}>
          {invalidMessage}
        </p>
      )}
      {helperText && (
        <p className="text-fg-muted text-xs" id={helperId}>
          {helperText}
        </p>
      )}
    </div>
  )
}
