<script setup lang="ts">
import LayoutGuest from '@/layouts/LayoutGuest.vue'
import SectionFullScreen from '@/components/ui/SectionFullScreen.vue'
import CardBox from '@/components/ui/CardBox.vue'
import { AppForm, AppField, AppButton, AppCheckbox, AppCodeField } from '@/components/form'
import * as yup from 'yup'
import { store } from '!/auth/login'
import { store as registerStore } from '!/auth/register'
import { parseBundle } from '!/auth/bundle'
import { store as cryptoStore } from '!/crypto'
import { popIntendedRoute } from '!/auth'
import { useRouter } from 'vue-router'
import { onUnmounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import type { ErrorResponse } from '!/api'
import * as cryptfns from '!/cryptfns'
import type { PrivateKeyLogin } from 'types'
import * as logger from '!/logger'
import BaseButton from '@/components/ui/BaseButton.vue'
import { humanizeError } from '!/index'

const login = store()
const register = registerStore()
const router = useRouter()
const crypto = cryptoStore()
const { t } = useI18n()

const config = ref()
const tokenConfig = ref()
const codeField = ref<{ clear: () => void } | null>(null)
const authenticationError = ref<string | null>(null)

register.getStatus()

const isTfaPrompt = (err: unknown) =>
  (err as ErrorResponse<unknown>)?.body?.message === 'two_factor_required'

const isBadCode = (err: unknown) =>
  (err as ErrorResponse<unknown>)?.body?.message === 'invalid_otp_token'

// Held only between the two steps. The signature nonce is single-use, so the
// second step calls withPrivateKey again and signs a fresh nonce.
const pending = ref<PrivateKeyLogin | null>(null)

const forget = () => (pending.value = null)

onUnmounted(forget)

const finish = () => {
  forget()
  router.push(popIntendedRoute() || { name: 'files' })
}

const init = () => {
  config.value = {
    initialValues: { remember: false },
    validationSchema: yup.object().shape({
      privateKey: yup
        .string()
        .required(t('auth.validation.privateKeyRequired'))
        .test({
          name: 'privateKey',
          message: t('auth.validation.privateKeyInvalid'),
          test: async (value) => {
            // A v2 account pastes its recovery bundle (`v1|ed:|x:`); a legacy
            // account pastes its RSA PEM. Accept either shape.
            if (value && value.includes('ed:') && value.includes('x:')) {
              const { identity, wrapping } = parseBundle(value)
              return Boolean(identity && wrapping)
            }
            try {
              await cryptfns.rsa.inputToKeyPair(value)
              return true
            } catch (err) {
              return false
            }
          }
        })
    }),
    onSubmit: async (values: PrivateKeyLogin) => {
      logger.debug(values)
      authenticationError.value = null

      try {
        await login.withPrivateKey(crypto, values)
        finish()
      } catch (err) {
        if (isTfaPrompt(err)) {
          pending.value = { ...values }
          initToken()
          return
        }

        const error = err as ErrorResponse<unknown>
        config.value.initialErrors = error.validation || {}
        authenticationError.value = humanizeError(err)
      }
    }
  }
}

const initToken = () => {
  tokenConfig.value = {
    initialValues: { token: '' },
    validationSchema: yup.object().shape({
      token: yup.string().required(t('auth.validation.tokenRequired'))
    }),
    onSubmit: async ({ token }: { token: string }) => {
      if (!pending.value) return
      authenticationError.value = null

      try {
        await login.withPrivateKey(crypto, { ...pending.value, token })
        finish()
      } catch (err) {
        authenticationError.value = humanizeError(err)
        codeField.value?.clear()

        if (!isBadCode(err)) {
          forget()
          tokenConfig.value = undefined
        }
      }
    }
  }
}

const back = () => {
  forget()
  tokenConfig.value = undefined
  authenticationError.value = null
}

init()
</script>
<template>
  <LayoutGuest>
    <SectionFullScreen v-slot="{ cardClass }">
      <CardBox :class="cardClass">
        <template v-if="pending && tokenConfig">
          <h1 class="text-2xl text-brownish-700 dark:text-white">
            {{ $t('auth.login.twoFactorTitle') }}
          </h1>
          <p class="mt-2 text-sm text-brownish-400 dark:text-brownish-50">
            {{ $t('auth.login.twoFactorBody') }}
          </p>

          <AppForm :config="tokenConfig" class="mt-8 space-y-6" v-slot="{ form, submit }">
            <AppCodeField
              ref="codeField"
              :form="form"
              :label="$t('auth.login.twoFactorLabel')"
              name="token"
              data-testid="login-two-factor"
              autofocus
              @complete="() => submit()"
            />

            <p v-if="authenticationError" class="text-sm text-redish-700 dark:text-redish-100">
              {{ authenticationError }}
            </p>

            <AppButton color="info" :form="form" type="submit">{{ $t('common.login') }}</AppButton>

            <BaseButton
              color="light"
              :label="$t('common.back')"
              class="float-right"
              @click="back"
            />
          </AppForm>
        </template>

        <template v-else>
          <h1 class="text-2xl text-brownish-700 dark:text-white">{{ $t('auth.login.title') }}</h1>
          <AppForm v-if="config" :config="config" class="mt-8 space-y-6" v-slot="{ form }">
            <AppField
              textarea
              :rows="10"
              :form="form"
              :label="$t('auth.privateKey.label')"
              name="privateKey"
              :placeholder="$t('auth.privateKey.placeholder')"
              :help="$t('auth.privateKey.help')"
            />
            <AppCheckbox :label="$t('auth.rememberMe')" :form="form" name="remember" />

            <p v-if="authenticationError" class="text-sm text-redish-400 dark:text-redish-100">
              {{ authenticationError }}
            </p>

            <AppButton color="info" :form="form" type="submit">{{ $t('common.login') }}</AppButton>

            <BaseButton
              :to="{ name: 'login' }"
              color="light"
              :label="$t('auth.privateKey.withCredentials')"
              class="float-right"
            />

            <div
              v-if="register.allowRegister !== false"
              class="text-sm font-medium text-brownish-500 dark:text-brownish-50"
            >
              {{ $t('auth.noAccountYet') }}
              <router-link
                :to="{ name: 'register' }"
                class="text-primary-700 hover:underline dark:text-primary-100"
                >{{ $t('auth.createAnAccount') }}</router-link
              >
            </div>
          </AppForm>
        </template>
      </CardBox>
    </SectionFullScreen>
  </LayoutGuest>
</template>
