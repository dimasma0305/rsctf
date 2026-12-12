import type { TFunction } from 'i18next'

/** Keep the keyboard default safe and name the operation on the confirmation button. */
export function confirmationProps(t: TFunction, action: string) {
  return {
    title: action,
    labels: { confirm: action, cancel: t('common.modal.cancel', 'Cancel') },
    cancelProps: { 'data-autofocus': true },
    closeButtonProps: { 'aria-label': t('common.button.close', 'Close') },
  }
}
