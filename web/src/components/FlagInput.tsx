import { TextInput, type TextInputProps } from '@mantine/core'
import { type Ref, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import misc from '@Styles/Misc.module.css'

interface FlagInputProps extends Omit<TextInputProps, 'label' | 'placeholder' | 'type'> {
  challengeId?: number
  masked?: boolean
  ref?: Ref<HTMLInputElement>
}

export function FlagInput({ challengeId, masked, ...props }: FlagInputProps) {
  const { t } = useTranslation()
  const [placeholder, setPlaceholder] = useState('flag{...}')
  useEffect(() => {
    const examples = t('challenge.content.flag_placeholders', { returnObjects: true }) as string[]
    setPlaceholder(examples[Math.floor(Math.random() * examples.length)] ?? 'flag{...}')
  }, [challengeId, t])

  return (
    <TextInput
      {...props}
      type={masked ? 'password' : 'text'}
      label={t('challenge.label.flag', 'Flag')}
      placeholder={placeholder}
      autoComplete="off"
      autoCapitalize="none"
      spellCheck={false}
      classNames={{ root: misc.flexGrow, input: misc.ffmono }}
    />
  )
}
