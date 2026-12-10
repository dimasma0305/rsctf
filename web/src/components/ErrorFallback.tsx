import { Button, Center, Text, Stack, Title, useMantineTheme, Group, Paper } from '@mantine/core'
import { FC, useEffect, useState } from 'react'
import { FallbackProps } from 'react-error-boundary'
import { useTranslation } from 'react-i18next'
import { ReportProblem } from '@Components/ReportProblem'
import { clearLocalCache } from '@Utils/Cache'
import { reportBrowserFailure } from '@Utils/ErrorTelemetry'
import { useIsMobile } from '@Utils/ThemeOverride'
import classes from '@Styles/ErrorFallback.module.css'

export const ErrorFallback: FC<FallbackProps> = ({ error, resetErrorBoundary }: FallbackProps) => {
  const theme = useMantineTheme()
  const { t } = useTranslation()
  const isMobile = useIsMobile()
  const [reference, setReference] = useState<string>()
  useEffect(() => {
    let active = true
    void reportBrowserFailure('ReactFailure', error).then((id) => {
      if (active) setReference(id)
    })
    return () => {
      active = false
    }
  }, [error])

  return (
    <Center
      component="main"
      id="main-content"
      data-error-fallback
      tabIndex={-1}
      mih="100dvh"
      p="md"
      className={classes.shell}
    >
      <Paper
        p={{ base: 'lg', sm: 'xl' }}
        maw="38rem"
        miw={isMobile ? 'auto' : '30rem'}
        w="100%"
        className={classes.card}
      >
        <Stack gap="md">
          <Title fw="bold" order={1} c={theme.primaryColor}>
            {t('common.error.encountered')}
          </Title>
          <Text role="alert" c="dimmed">
            {t(
              'common.content.page_error_help',
              'This page could not be displayed. Try again, or return to the event list.'
            )}
          </Text>
          <Group className={classes.actions}>
            <Button onClick={resetErrorBoundary}>{t('common.button.try_again')}</Button>
            <Button component="a" href="/games" variant="default">
              {t('common.button.browse_events', 'Browse events')}
            </Button>
          </Group>
          {reference && (
            <Text size="sm" style={{ overflowWrap: 'anywhere' }}>
              Reference: {reference}
            </Text>
          )}
          <ReportProblem reference={reference} />
          <Button variant="default" onClick={clearLocalCache}>
            {t('common.tab.account.clean_cache')}
          </Button>
        </Stack>
      </Paper>
    </Center>
  )
}
