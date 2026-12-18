#include "CaperVoiceDSP.h"
#include <math.h>

static float limit(float value, float low, float high) {
    return fmaxf(low, fminf(high, value));
}

typedef struct {
    int strength;
    double sampleRate;
    float warmth, presence, makeup;
    float hp, low180, low1000, low3000;
    float compAttack, compRelease, invCompRatio;
    float limAttack, limRelease;
} CachedVoiceCoeffs;

void CaperProcessVoice(int16_t *samples, unsigned frames, double sampleRate, int inputGain, int strength, CaperVoiceDSP *state) {
    const float amount = limit(strength / 100.f, 0, 1);
    const float input = limit(inputGain / 100.f, 0, 2);
    if (amount == 0.f) {
        if (inputGain == 100) return;
        const float scale = input / 32768.f;
        for (unsigned i = 0; i < frames; i++) {
            float sample = samples[i] * scale;
            samples[i] = (int16_t)lrintf(limit(sample, -1.f, 0.999969f) * 32767.f);
        }
        return;
    }
    // Cache transcendental coefficients per thread so steady-state 100 Hz
    // callbacks don't recompute 3 powf + 3 expf on every 10 ms frame.
    static _Thread_local CachedVoiceCoeffs cached = {.strength = -1, .sampleRate = 0.0};
    if (cached.strength != strength || cached.sampleRate != sampleRate) {
        const float rate = (float)sampleRate;
        cached.strength = strength;
        cached.sampleRate = sampleRate;
        cached.warmth = powf(10.f, 2.f * amount / 20.f) - 1.f;
        cached.presence = powf(10.f, 1.5f * amount / 20.f) - 1.f;
        cached.makeup = powf(1.35f, amount);
        cached.hp = 1.f / (1.f + 2.f * 3.14159265f * 75.f * amount / rate);
        cached.low180 = 1.f - expf(-2.f * 3.14159265f * 180.f / rate);
        cached.low1000 = 1.f - expf(-2.f * 3.14159265f * 1000.f / rate);
        cached.low3000 = 1.f - expf(-2.f * 3.14159265f * 3000.f / rate);
        cached.compAttack = 1.f / (rate * 0.008f);
        cached.compRelease = 1.f / (rate * 0.18f);
        cached.invCompRatio = 1.f / (1.f + 2.f * amount);
        cached.limAttack = 1.f / (rate * 0.002f);
        cached.limRelease = 1.f / (rate * 0.08f);
    }
    const float warmth = cached.warmth;
    const float presence = cached.presence;
    const float makeup = cached.makeup;
    const float hp = cached.hp;
    const float low180 = cached.low180;
    const float low1000 = cached.low1000;
    const float low3000 = cached.low3000;
    const float compAttack = cached.compAttack;
    const float compRelease = cached.compRelease;
    const float invCompRatio = cached.invCompRatio;
    const float limAttack = cached.limAttack;
    const float limRelease = cached.limRelease;
    const float threshold = 0.0630957f; // -24 dBFS
    const float ceiling = 0.794328f; // -2 dBFS
    const float inputScale = input / 32768.f;
    for (unsigned i = 0; i < frames; i++) {
        float sample = samples[i] * inputScale;
        float filtered = hp * (state->hpOutput + sample - state->hpInput);
        state->hpInput = sample; state->hpOutput = filtered;
        state->low180 += low180 * (filtered - state->low180);
        state->low1000 += low1000 * (filtered - state->low1000);
        state->low3000 += low3000 * (filtered - state->low3000);
        sample = filtered + warmth * state->low180 + presence * (state->low3000 - state->low1000);

        float magnitude = fabsf(sample);
        state->compressorEnvelope += (magnitude - state->compressorEnvelope) *
            (magnitude > state->compressorEnvelope ? compAttack : compRelease);
        if (state->compressorEnvelope > threshold) {
            float desired = threshold + (state->compressorEnvelope - threshold) * invCompRatio;
            sample *= desired / state->compressorEnvelope;
        }
        sample *= makeup;
        magnitude = fabsf(sample);
        state->limiterEnvelope += (magnitude - state->limiterEnvelope) *
            (magnitude > state->limiterEnvelope ? limAttack : limRelease);
        if (state->limiterEnvelope > ceiling) { sample *= ceiling / state->limiterEnvelope; }
        samples[i] = (int16_t)lrintf(limit(sample, -1.f, 0.999969f) * 32767.f);
    }
}

void CaperProcessVoiceEpochs(int16_t *samples, const uint32_t *epochs, unsigned frames,
                             double sampleRate, int inputGain, int strength,
                             CaperVoiceDSP *state, uint32_t *lastEpoch) {
    unsigned first = 0;
    while (first < frames) {
        uint32_t epoch = epochs[first];
        unsigned end = first + 1;
        while (end < frames && epochs[end] == epoch) end++;
        if (*lastEpoch != epoch) {
            *state = (CaperVoiceDSP){0};
            *lastEpoch = epoch;
        }
        CaperProcessVoice(samples + first, end - first, sampleRate, inputGain, strength, state);
        first = end;
    }
}
