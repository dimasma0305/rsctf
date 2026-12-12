import { Button, Center, Text, Stack, Title, useMantineTheme, Group, Paper } from '@mantine/core'
import { FC, useEffect, useMemo, useState } from 'react'
import { FallbackProps } from 'react-error-boundary'
import { useTranslation } from 'react-i18next'
import { ReportProblem } from '@Components/ReportProblem'
import { ErrorReceipt } from '@Components/ui/ErrorReference'
import { clearLocalCache } from '@Utils/Cache'
import { reportBrowserFailure, retryBrowserFailure } from '@Utils/ErrorTelemetry'
import { useIsMobile } from '@Utils/ThemeOverride'
import classes from '@Styles/ErrorFallback.module.css'

export const ErrorFallback: FC<FallbackProps> = ({ error, resetErrorBoundary }: FallbackProps) => {
  const theme = useMantineTheme()
  const { t } = useTranslation()
  const isMobile = useIsMobile()
  const [reference, setReference] = useState<string>()
  const [reporting, setReporting] = useState(true)
  const [retries, setRetries] = useState(0)
  // React can throw a primitive; keep one private identity for deduplication and retry.
  const diagnosticKey = useMemo(() => (typeof error === 'object' && error !== null ? error : {}), [error])
  useEffect(() => {
    let active = true
    setReference(undefined)
    setReporting(true)
    setRetries(0)
    void reportBrowserFailure('ReactFailure', diagnosticKey).then((id) => {
      if (active) {
        setReference(id)
        setReporting(false)
      }
    })
    return () => {
      active = false
    }
  }, [diagnosticKey])
  const retryReport = () => {
    if (reporting || retries >= 2) return
    setRetries((value) => value + 1)
    setReporting(true)
    void retryBrowserFailure('ReactFailure', diagnosticKey).then((id) => {
      setReference(id)
      setReporting(false)
    })
  }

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
          {reporting && (
            <Text size="sm" role="status">
              {t('common.error_report.reporting', 'Reporting this error…')}
            </Text>
          )}
          {reference && <ErrorReceipt reference={reference} />}
          {!reporting && !reference && (
            <Stack gap="xs" align="flex-start">
              <Text size="sm" role="alert">
                {t('common.error_report.failed', 'Automatic reporting failed.')}
              </Text>
              {retries < 2 && (
                <Button variant="default" onClick={retryReport}>
                  {t('common.error_report.retry', 'Try reporting again')}
                </Button>
              )}
            </Stack>
          )}
          {reference && <ReportProblem reference={reference} />}
          <Button variant="default" onClick={clearLocalCache}>
            {t('common.tab.account.clean_cache')}
          </Button>
        </Stack>
      </Paper>
    </Center>
  )
}
