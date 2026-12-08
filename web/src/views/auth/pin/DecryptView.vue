<script setup lang="ts">
import LayoutGuest from '@/layouts/LayoutGuest.vue'
import SectionFullScreen from '@/components/ui/SectionFullScreen.vue'
import CardBox from '@/components/ui/CardBox.vue'
import { AppForm, AppField, AppButton, AppCodeField } from '@/components/form'
import * as yup from 'yup'
import { store as loginStore } from '!/auth/login'
import { store as cryptoStore } from '!/crypto'
import { pk, popIntendedRoute } from '!/auth'
import { useRouter } from 'vue-router'
import { computed, onUnmounted, ref } from 'vue'
import { useI18n } from 'vue-i18n'
import type { ErrorResponse } from '!/api'
import type { Credentials } from 'types'
import { humanizeError } from '!/index'
import BaseButton from '@/components/ui/BaseButton.vue'

const login = loginStore()
const router = useRouter()
const crypto = cryptoStore()
const { t } = useI18n()

const config = ref()
const tokenConfig = ref()
const codeField = ref<{ clear: () => void } | null>(null)
const authenticationError = ref<string | null>(null)

const isTfaPrompt = (err: unknown) =>
  (err as ErrorResponse<unknown>)?.body?.message === 'two_factor_required'

const isBadCode = (err: unknown) =>
  (err as ErrorResponse<unknown>)?.body?.message === 'invalid_otp_token'

// The PIN stays only until the code step succeeds. A retry signs a new nonce.
const pendingPin = ref<string | null>(null)

const forget = () => (pendingPin.value = null)

onUnmounted(forget)

/**
 * Email of the account that has stored private key with pin
 */
const email = computed(() => {
  const e = pk.getPinEmail()

  return e || undefined
})

/**
 * Forget the stored private key and redirect to login page
 */
const forgetPin = async () => {
  await pk.clearPin()
}

const finish = () => {
  forget()
  router.push(popIntendedRoute() || { name: 'files' })
}

const init = () => {
  if (!pk.hasPin()) {
    return router.push({ name: 'login', replace: true })
  }

  config.value = {
    initialValues: {
      password: ''
    },
    validationSchema: yup.object().shape({
      password: yup.string().required(t('auth.validation.passwordRequired'))
    }),
    onSubmit: async (values: Credentials) => {
      authenticationError.value = null
      try {
        await login.withPin(crypto, values.password)
        finish()
      } catch (err) {
        if (isTfaPrompt(err)) {
          pendingPin.value = values.password
          initToken()
          return
        }

        if (err instanceof pk.LockScreenReset) {
          router.replace({ name: 'login' })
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
      if (!pendingPin.value) return
      authenticationError.value = null

      try {
        await login.withPin(crypto, pendingPin.value, token)
        finish()
      } catch (err) {
        if (err instanceof pk.LockScreenReset) {
          router.replace({ name: 'login' })
          return
        }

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
      <CardBox :class="cardClass" v-if="config">
        <template v-if="pendingPin && tokenConfig">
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

            <AppButton color="info" :form="form" type="submit">{{ $t('auth.unlock') }}</AppButton>

            <BaseButton color="light" :label="$t('common.back')" class="float-right" @click="back" />
          </AppForm>
        </template>

        <template v-else>
          <h1 class="text-2xl text-brownish-700 dark:text-white mb-5">{{ $t('auth.decrypt.title') }}</h1>
          <p>
            {{ $t('auth.decrypt.aboutToUnlock') }} <strong>{{ email }}</strong>
            {{ $t('auth.decrypt.notYou') }}
            <router-link :to="{ name: 'login' }" @click="forgetPin" class="regular-link">{{
              $t('auth.decrypt.loginLink')
            }}</router-link>
          </p>

          <AppForm :config="config" class="mt-8 space-y-6" v-slot="{ form }">
            <AppField
              type="password"
              :form="form"
              :label="$t('auth.yourPassword')"
              name="password"
              autocomplete="off"
              placeholder="••••••••"
              :autofocus="true"
            />

            <p v-if="authenticationError" class="text-sm text-redish-400 dark:text-redish-100">
              {{ authenticationError }}
            </p>

            <AppButton color="info" :form="form" type="submit">{{ $t('auth.unlock') }}</AppButton>
          </AppForm>
        </template>
      </CardBox>
    </SectionFullScreen>
  </LayoutGuest>
</template>
