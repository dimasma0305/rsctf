import { ActionIcon, Menu, Text, UnstyledButton } from '@mantine/core'
import { mdiCheck, mdiTranslate } from '@mdi/js'
import { Icon } from '@mdi/react'
import { useTranslation } from 'react-i18next'
import { LanguageMap, useLanguage } from '@Utils/I18n'
import header from '@Styles/AppHeader.module.css'
import navbar from '@Styles/AppNavbar.module.css'
import classes from '@Styles/LanguageMenu.module.css'

type LanguageMenuProps = { placement: 'header' | 'navbar'; compact?: boolean }

export function LanguageMenu({ placement, compact }: LanguageMenuProps) {
  const { t } = useTranslation()
  const { language, setLanguage, supportedLanguages } = useLanguage()
  const title = t('common.tab.language', 'Language')
  const current = LanguageMap[language] ?? language
  const label = `${title}: ${current}`
  const inHeader = placement === 'header'

  return (
    <Menu
      position={inHeader ? 'bottom' : 'right-end'}
      offset={inHeader ? 20 : 18}
      middlewares={{ shift: { padding: 12 }, flip: true }}
      width="min(15rem, calc(100vw - 1.5rem))"
      checkIcon={<Icon path={mdiCheck} size={0.8} aria-hidden="true" />}
      classNames={classes}
    >
      <Menu.Target>
        {inHeader ? (
          <ActionIcon size="xl" className={header.button} aria-label={label}>
            <Icon path={mdiTranslate} size={0.9} aria-hidden="true" />
          </ActionIcon>
        ) : (
          <UnstyledButton
            className={compact ? navbar.link : navbar.preferenceButton}
            aria-label={label}
            title={title}
          >
            <span className={navbar.linkIcon} aria-hidden="true">
              <Icon path={mdiTranslate} size={0.85} />
            </span>
            {!compact && (
              <Text component="span" size="xs" fw={650} truncate>
                {current}
              </Text>
            )}
          </UnstyledButton>
        )}
      </Menu.Target>
      <Menu.Dropdown aria-label={title} data-header={inHeader || undefined}>
        <Menu.Label aria-hidden="true">{title}</Menu.Label>
        {supportedLanguages.map((lang) => {
          // Keep the decorative flag out of the text Mantine matches for keyboard navigation.
          const name = LanguageMap[lang] ?? lang
          const flag = name.match(/^\p{Regional_Indicator}{2}/u)?.[0]
          return (
            <Menu.RadioItem
              key={lang}
              lang={lang}
              value={lang}
              checked={lang === language}
              data-autofocus={lang === language || undefined}
              onChange={() => setLanguage(lang)}
              closeMenuOnClick
              rightSection={flag && <span aria-hidden="true">{flag}</span>}
            >
              {name.slice(flag?.length ?? 0).trim()}
            </Menu.RadioItem>
          )
        })}
      </Menu.Dropdown>
    </Menu>
  )
}
