import { Button, Group, Input, NumberInput, Slider } from '@mantine/core'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import classes from '@Styles/PercentageField.module.css'

/** NumberInput can emit strings while editing. Empty input must never become zero. */
export function parsePercentage(value: string | number): number | null {
  if (typeof value === 'string' && !/^(?:\d+(?:\.\d*)?|\.\d+)$/.test(value)) return null
  const number = Number(value)
  return Number.isFinite(number) && number >= 0 && number <= 100 ? number : null
}

interface PercentageFieldProps {
  label: string
  value: string | number
  onChange: (value: string | number) => void
  disabled?: boolean
  errorMessage: string
  result: string
  savedValue: number
  defaultValue: number
}

export function PercentageField({
  label,
  value,
  onChange,
  disabled,
  errorMessage,
  result,
  savedValue,
  defaultValue,
}: PercentageFieldProps) {
  const id = useId()
  const { t } = useTranslation()
  const percentage = parsePercentage(value)
  const invalid = percentage === null

  return (
    <div className={classes.field} role="group" aria-label={label}>
      <div className={classes.header}>
        <Input.Label htmlFor={id} required>
          {label}
        </Input.Label>
        <NumberInput
          id={id}
          value={value}
          min={0}
          max={100}
          clampBehavior="none"
          hideControls
          rightSection="%"
          rightSectionWidth="1.5rem"
          rightSectionPointerEvents="none"
          required
          attributes={{ input: { 'aria-describedby': id + '-result' } }}
          error={invalid}
          disabled={disabled}
          onChange={onChange}
          className={classes.number}
        />
      </div>
      <Slider
        min={0}
        max={100}
        step={1}
        label={null}
        value={percentage ?? savedValue}
        onChange={onChange}
        disabled={disabled}
        thumbLabel={label}
        thumbProps={{ 'aria-describedby': id + '-result' }}
        thumbValueText={invalid ? errorMessage : percentage + '%'}
        className={classes.slider}
      />
      <div className={classes.limits} aria-hidden="true">
        <span>0%</span>
        <span>50%</span>
        <span>100%</span>
      </div>
      <div id={id + '-result'} role="status" className={classes.result} data-invalid={invalid || undefined}>
        {invalid ? errorMessage : result}
      </div>
      <Group gap="xs" mt="xs">
        <Button size="xs" type="button" variant="default" disabled={disabled} onClick={() => onChange(defaultValue)}>
          {t('common.button.reset')}
        </Button>
        <Button size="xs" type="button" variant="subtle" disabled={disabled} onClick={() => onChange(savedValue)}>
          {t('common.button.cancel')}
        </Button>
      </Group>
    </div>
  )
}
