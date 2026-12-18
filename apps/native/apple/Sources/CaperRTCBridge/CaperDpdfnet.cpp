#include "CaperDpdfnet.h"
#include <onnxruntime_cxx_api.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <cstdlib>
#include <memory>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
constexpr int kHop = 480, kN = 960, kM = kN / 2, kBins = 481, kState = 90228;
constexpr float kInvM = 1.0f / static_cast<float>(kM);
constexpr float kC5_1 = 0.30901699437494745f;
constexpr float kS5_1 = 0.9510565162951535f;
constexpr float kC5_2 = -0.8090169943749475f;
constexpr float kS5_2 = 0.5877852522924731f;
constexpr float kS3 = 0.8660254037844386f;

struct Pair {
    float re;
    float im;
};

inline Pair cmul(float ar, float ai, float br, float bi) {
    return {ar * br - ai * bi, ar * bi + ai * br};
}

// Single-precision 480-point real-to-complex Stockham FFT (N = 960 = 2 * 5 * 3 * 4 * 4 * 2).
// Avoids std::complex<double> (__muldc3) and halves the transform size vs complex 960-pt FFT.
struct RealFftTables {
    std::array<std::array<float, 4>, 5> fwdR3{}, invR3{};
    std::array<std::array<float, 6>, 15> fwdR4_15{}, invR4_15{};
    std::array<std::array<float, 6>, 60> fwdR4_60{}, invR4_60{};
    std::array<Pair, 240> fwdR2{}, invR2{};
    std::array<Pair, kM / 2> realTw{};
    std::array<float, kN> window{};
    std::array<float, kN> invWindow{};

    RealFftTables() {
        const double pi = std::acos(-1.0);
        const double tau = 2.0 * pi;
        auto fillR3 = [&](auto &dst, double sign) {
            for (int k = 0; k < 5; ++k) {
                double base = sign * tau * k / 15.0;
                dst[k] = {static_cast<float>(std::cos(base)), static_cast<float>(std::sin(base)),
                          static_cast<float>(std::cos(base * 2.0)), static_cast<float>(std::sin(base * 2.0))};
            }
        };
        auto fillR4 = [&](auto &dst, int l, double sign) {
            double denom = static_cast<double>(l * 4);
            for (int k = 0; k < l; ++k) {
                double base = sign * tau * k / denom;
                dst[k] = {static_cast<float>(std::cos(base)), static_cast<float>(std::sin(base)),
                          static_cast<float>(std::cos(base * 2.0)), static_cast<float>(std::sin(base * 2.0)),
                          static_cast<float>(std::cos(base * 3.0)), static_cast<float>(std::sin(base * 3.0))};
            }
        };
        auto fillR2 = [&](auto &dst, double sign) {
            for (int k = 0; k < 240; ++k) {
                double angle = sign * tau * k / 480.0;
                dst[k] = {static_cast<float>(std::cos(angle)), static_cast<float>(std::sin(angle))};
            }
        };
        fillR3(fwdR3, -1.0);
        fillR3(invR3, 1.0);
        fillR4(fwdR4_15, 15, -1.0);
        fillR4(invR4_15, 15, 1.0);
        fillR4(fwdR4_60, 60, -1.0);
        fillR4(invR4_60, 60, 1.0);
        fillR2(fwdR2, -1.0);
        fillR2(invR2, 1.0);
        for (int k = 0; k < kM / 2; ++k) {
            double angle = -tau * k / static_cast<double>(kN);
            realTw[k] = {static_cast<float>(std::cos(angle)), static_cast<float>(std::sin(angle))};
        }
        for (int i = 0; i < kN; ++i) {
            double sine = std::sin(pi * (i + 0.5) / kN);
            float w = static_cast<float>(std::sin((pi / 2.0) * sine * sine));
            window[i] = w;
            invWindow[i] = w * kInvM;
        }
    }
};

const RealFftTables &sharedTables() {
    static const RealFftTables tables;
    return tables;
}

inline void stageR5(const Pair *src, Pair *dst, bool inverse) {
    const float s1 = inverse ? kS5_1 : -kS5_1;
    const float s2 = inverse ? kS5_2 : -kS5_2;
    for (int g = 0; g < 96; ++g) {
        const Pair x0 = src[g];
        const Pair x1 = src[g + 96];
        const Pair x2 = src[g + 192];
        const Pair x3 = src[g + 288];
        const Pair x4 = src[g + 384];

        const float t1r = x1.re + x4.re, t1i = x1.im + x4.im;
        const float t2r = x2.re + x3.re, t2i = x2.im + x3.im;
        const float t3r = x1.re - x4.re, t3i = x1.im - x4.im;
        const float t4r = x2.re - x3.re, t4i = x2.im - x3.im;

        const float m1r = x0.re + kC5_1 * t1r + kC5_2 * t2r;
        const float m1i = x0.im + kC5_1 * t1i + kC5_2 * t2i;
        const float m2r = x0.re + kC5_2 * t1r + kC5_1 * t2r;
        const float m2i = x0.im + kC5_2 * t1i + kC5_1 * t2i;

        const float n1r = s1 * t3r + s2 * t4r;
        const float n1i = s1 * t3i + s2 * t4i;
        const float n2r = s2 * t3r - s1 * t4r;
        const float n2i = s2 * t3i - s1 * t4i;

        const int o = g * 5;
        dst[o] = {x0.re + t1r + t2r, x0.im + t1i + t2i};
        dst[o + 1] = {m1r - n1i, m1i + n1r};
        dst[o + 4] = {m1r + n1i, m1i - n1r};
        dst[o + 2] = {m2r - n2i, m2i + n2r};
        dst[o + 3] = {m2r + n2i, m2i - n2r};
    }
}

inline void stageR3(const Pair *src, Pair *dst, const std::array<std::array<float, 4>, 5> &tw, bool inverse) {
    const float s3 = inverse ? kS3 : -kS3;
    for (int g = 0; g < 32; ++g) {
        const int s0 = g * 5, s1 = (g + 32) * 5, s2 = (g + 64) * 5, d0 = g * 15;
        for (int k = 0; k < 5; ++k) {
            const Pair x0 = src[s0 + k];
            const Pair x1 = cmul(src[s1 + k].re, src[s1 + k].im, tw[k][0], tw[k][1]);
            const Pair x2 = cmul(src[s2 + k].re, src[s2 + k].im, tw[k][2], tw[k][3]);

            const float t1r = x1.re + x2.re, t1i = x1.im + x2.im;
            const float t2r = (x1.re - x2.re) * s3, t2i = (x1.im - x2.im) * s3;
            const float mr = x0.re - 0.5f * t1r, mi = x0.im - 0.5f * t1i;

            dst[d0 + k] = {x0.re + t1r, x0.im + t1i};
            dst[d0 + k + 5] = {mr - t2i, mi + t2r};
            dst[d0 + k + 10] = {mr + t2i, mi - t2r};
        }
    }
}

template <int L>
inline void stageR4(const Pair *src, Pair *dst, const std::array<std::array<float, 6>, L> &tw, bool inverse) {
    constexpr int kNextL = L * 4;
    constexpr int kSCount = kM / kNextL;
    for (int g = 0; g < kSCount; ++g) {
        const int s0 = g * L, s1 = (g + kSCount) * L, s2 = (g + 2 * kSCount) * L, s3 = (g + 3 * kSCount) * L;
        const int d0 = g * kNextL;
        for (int k = 0; k < L; ++k) {
            const Pair x0 = src[s0 + k];
            const Pair x1 = cmul(src[s1 + k].re, src[s1 + k].im, tw[k][0], tw[k][1]);
            const Pair x2 = cmul(src[s2 + k].re, src[s2 + k].im, tw[k][2], tw[k][3]);
            const Pair x3 = cmul(src[s3 + k].re, src[s3 + k].im, tw[k][4], tw[k][5]);

            const float a0r = x0.re + x2.re, a0i = x0.im + x2.im;
            const float a1r = x0.re - x2.re, a1i = x0.im - x2.im;
            const float a2r = x1.re + x3.re, a2i = x1.im + x3.im;
            const float a3r = x1.re - x3.re, a3i = x1.im - x3.im;

            dst[d0 + k] = {a0r + a2r, a0i + a2i};
            dst[d0 + k + 2 * L] = {a0r - a2r, a0i - a2i};
            if (inverse) {
                dst[d0 + k + L] = {a1r - a3i, a1i + a3r};
                dst[d0 + k + 3 * L] = {a1r + a3i, a1i - a3r};
            } else {
                dst[d0 + k + L] = {a1r + a3i, a1i - a3r};
                dst[d0 + k + 3 * L] = {a1r - a3i, a1i + a3r};
            }
        }
    }
}

inline void stageR2_240(const Pair *src, Pair *dst, const std::array<Pair, 240> &tw) {
    for (int k = 0; k < 240; ++k) {
        const Pair a = src[k];
        const Pair t = cmul(src[k + 240].re, src[k + 240].im, tw[k].re, tw[k].im);
        dst[k] = {a.re + t.re, a.im + t.im};
        dst[k + 240] = {a.re - t.re, a.im - t.im};
    }
}

inline void fft480(const RealFftTables &tables, Pair *bufA, Pair *bufB, bool inverse) {
    stageR5(bufA, bufB, inverse);
    if (inverse) {
        stageR3(bufB, bufA, tables.invR3, true);
        stageR4<15>(bufA, bufB, tables.invR4_15, true);
        stageR4<60>(bufB, bufA, tables.invR4_60, true);
        stageR2_240(bufA, bufB, tables.invR2);
    } else {
        stageR3(bufB, bufA, tables.fwdR3, false);
        stageR4<15>(bufA, bufB, tables.fwdR4_15, false);
        stageR4<60>(bufB, bufA, tables.fwdR4_60, false);
        stageR2_240(bufA, bufB, tables.fwdR2);
    }
}

std::vector<float> parseState(const char *csv) {
    std::vector<float> values;
    values.reserve(512);
    const char *p = csv;
    while (p && *p) {
        char *end = nullptr;
        float val = std::strtof(p, &end);
        if (end == p) throw std::runtime_error("Invalid model state metadata");
        values.push_back(val);
        while (*end == ',' || *end == ' ' || *end == '\t' || *end == '\n' || *end == '\r') ++end;
        p = end;
    }
    return values;
}

Ort::Env &sharedEnv() {
    static Ort::Env *env = new Ort::Env(ORT_LOGGING_LEVEL_WARNING, "Caper microphone");
    return *env;
}
}

struct CaperDpdfnet {
    Ort::SessionOptions options;
    Ort::Session session{nullptr};
    Ort::MemoryInfo memory{Ort::MemoryInfo::CreateCpu(OrtArenaAllocator, OrtMemTypeDefault)};
    Ort::RunOptions runOptions{nullptr};
    std::array<float, kN> analysis{};
    std::array<float, kHop> ola{};
    std::array<Pair, kM> fftA{}, fftB{};
    std::array<float, kBins * 2> spec{};
    std::array<float, kBins * 2> enhanced{};
    std::vector<float> stateA;
    std::vector<float> stateB;
    std::vector<float> initialState;
    std::vector<int64_t> specOutShape;
    std::vector<int64_t> stateOutShape;
    std::array<Ort::Value, 2> inputsA{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> outputsA{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> inputsB{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> outputsB{Ort::Value{nullptr}, Ort::Value{nullptr}};
    bool stateInA = true;
    bool primed = false;

    explicit CaperDpdfnet(const char *modelPath) {
        (void)sharedTables();
        options.SetGraphOptimizationLevel(GraphOptimizationLevel::ORT_ENABLE_ALL);
        options.SetExecutionMode(ExecutionMode::ORT_SEQUENTIAL);
        options.SetIntraOpNumThreads(1);
        options.SetInterOpNumThreads(1);
        options.AddConfigEntry("session.intra_op.allow_spinning", "0");
        options.AddConfigEntry("session.inter_op.allow_spinning", "0");
        options.AddConfigEntry("session.set_denormal_as_zero", "1");
        session = Ort::Session(sharedEnv(), modelPath, options);
        auto metadata = session.GetModelMetadata();
        auto allocator = Ort::AllocatorWithDefaultOptions();
        auto erb = metadata.LookupCustomMetadataMapAllocated("erb_norm_init", allocator);
        auto spectrum = metadata.LookupCustomMetadataMapAllocated("spec_norm_init", allocator);
        auto normSize = metadata.LookupCustomMetadataMapAllocated("erb_norm_state_size", allocator);
        if (!erb || !spectrum || !normSize) throw std::runtime_error("Missing model state metadata");
        auto erbValues = parseState(erb.get()), specValues = parseState(spectrum.get());
        initialState.assign(kState, 0);
        if (std::stoi(normSize.get()) != static_cast<int>(erbValues.size()) ||
            erbValues.size() + specValues.size() > initialState.size())
            throw std::runtime_error("Unexpected model state metadata");
        std::copy(erbValues.begin(), erbValues.end(), initialState.begin());
        std::copy(specValues.begin(), specValues.end(), initialState.begin() + erbValues.size());
        stateA.assign(kState, 0);
        stateB.assign(kState, 0);
        std::copy(initialState.begin(), initialState.end(), stateA.begin());
        // First-run graph compilation must not delay a live capture hop. Warm
        // against a separate initial state so it cannot alter live recurrence,
        // and capture the exact output shapes for zero-allocation inference.
        std::array<float, kBins * 2> silence{};
        auto warmState = initialState;
        std::array<int64_t, 4> specShape{1, 1, kBins, 2};
        std::array<int64_t, 1> stateShape{kState};
        std::array<Ort::Value, 2> warmInputs{
            Ort::Value::CreateTensor<float>(memory, silence.data(), silence.size(), specShape.data(), specShape.size()),
            Ort::Value::CreateTensor<float>(memory, warmState.data(), warmState.size(), stateShape.data(), stateShape.size())};
        static constexpr const char *inputNames[] = {"spec", "state_in"};
        static constexpr const char *outputNames[] = {"spec_e", "state_out"};
        auto warmOutputs = session.Run(runOptions, inputNames, warmInputs.data(), 2, outputNames, 2);
        if (warmOutputs.size() != 2 ||
            warmOutputs[0].GetTensorTypeAndShapeInfo().GetElementCount() != kBins * 2 ||
            warmOutputs[1].GetTensorTypeAndShapeInfo().GetElementCount() != kState)
            throw std::runtime_error("Unexpected model output shape");
        specOutShape = warmOutputs[0].GetTensorTypeAndShapeInfo().GetShape();
        stateOutShape = warmOutputs[1].GetTensorTypeAndShapeInfo().GetShape();
        inputsA[0] = Ort::Value::CreateTensor<float>(memory, spec.data(), spec.size(), specShape.data(), specShape.size());
        inputsA[1] = Ort::Value::CreateTensor<float>(memory, stateA.data(), stateA.size(), stateShape.data(), stateShape.size());
        outputsA[0] = Ort::Value::CreateTensor<float>(memory, enhanced.data(), enhanced.size(), specOutShape.data(), specOutShape.size());
        outputsA[1] = Ort::Value::CreateTensor<float>(memory, stateB.data(), stateB.size(), stateOutShape.data(), stateOutShape.size());
        inputsB[0] = Ort::Value::CreateTensor<float>(memory, spec.data(), spec.size(), specShape.data(), specShape.size());
        inputsB[1] = Ort::Value::CreateTensor<float>(memory, stateB.data(), stateB.size(), stateShape.data(), stateShape.size());
        outputsB[0] = Ort::Value::CreateTensor<float>(memory, enhanced.data(), enhanced.size(), specOutShape.data(), specOutShape.size());
        outputsB[1] = Ort::Value::CreateTensor<float>(memory, stateA.data(), stateA.size(), stateOutShape.data(), stateOutShape.size());
    }

    void reset() {
        // Copy in place so stateA/stateB buffers never reallocate underneath pre-bound tensors.
        std::copy(initialState.begin(), initialState.end(), stateA.begin());
        stateInA = true;
        analysis.fill(0); ola.fill(0); primed = false;
    }

    void inferStep() {
        static constexpr const char *inputNames[] = {"spec", "state_in"};
        static constexpr const char *outputNames[] = {"spec_e", "state_out"};
        if (stateInA) {
            session.Run(runOptions, inputNames, inputsA.data(), 2, outputNames, outputsA.data(), 2);
        } else {
            session.Run(runOptions, inputNames, inputsB.data(), 2, outputNames, outputsB.data(), 2);
        }
        stateInA = !stateInA;
    }

    void process(const float input[kHop], float output[kHop]) {
        const auto &tables = sharedTables();
        std::move(analysis.begin() + kHop, analysis.end(), analysis.begin());
        std::copy_n(input, kHop, analysis.begin() + kHop);

        for (int m = 0; m < kM; ++m) {
            const int i0 = m * 2;
            fftA[m] = {analysis[i0] * tables.window[i0], analysis[i0 + 1] * tables.window[i0 + 1]};
        }
        fft480(tables, fftA.data(), fftB.data(), false);

        spec[0] = fftB[0].re + fftB[0].im;
        spec[1] = 0.0f;
        spec[kM * 2] = fftB[0].re - fftB[0].im;
        spec[kM * 2 + 1] = 0.0f;
        spec[kM] = fftB[kM / 2].re;
        spec[kM + 1] = -fftB[kM / 2].im;
        for (int k = 1; k < kM / 2; ++k) {
            const Pair z = fftB[k];
            const Pair mr = fftB[kM - k];
            const float er = 0.5f * (z.re + mr.re);
            const float ei = 0.5f * (z.im - mr.im);
            const float or_ = 0.5f * (z.im + mr.im);
            const float oi = -0.5f * (z.re - mr.re);
            const Pair t = cmul(or_, oi, tables.realTw[k].re, tables.realTw[k].im);
            spec[k * 2] = er + t.re;
            spec[k * 2 + 1] = ei + t.im;
            const int mirror = kM - k;
            spec[mirror * 2] = er - t.re;
            spec[mirror * 2 + 1] = -(ei - t.im);
        }

        inferStep();

        fftA[0] = {0.5f * (enhanced[0] + enhanced[kM * 2]), 0.5f * (enhanced[0] - enhanced[kM * 2])};
        fftA[kM / 2] = {enhanced[kM], -enhanced[kM + 1]};
        for (int k = 1; k < kM / 2; ++k) {
            const int mirror = kM - k;
            const float xkr = enhanced[k * 2], xki = enhanced[k * 2 + 1];
            const float xmr = enhanced[mirror * 2], xmi = enhanced[mirror * 2 + 1];
            const float er = 0.5f * (xkr + xmr);
            const float ei = 0.5f * (xki - xmi);
            const float dr = 0.5f * (xkr - xmr);
            const float di = 0.5f * (xki + xmi);
            const Pair o = cmul(dr, di, tables.realTw[k].re, -tables.realTw[k].im);
            fftA[k] = {er - o.im, ei + o.re};
            fftA[mirror] = {er + o.im, o.re - ei};
        }

        fft480(tables, fftA.data(), fftB.data(), true);

        constexpr int kHalfM = kHop / 2;
        for (int m = 0; m < kHalfM; ++m) {
            const int i0 = m * 2, i1 = i0 + 1;
            const float out0 = ola[i0] + fftB[m].re * tables.invWindow[i0];
            const float out1 = ola[i1] + fftB[m].im * tables.invWindow[i1];
            ola[i0] = fftB[m + kHalfM].re * tables.invWindow[i0 + kHop];
            ola[i1] = fftB[m + kHalfM].im * tables.invWindow[i1 + kHop];
            if (!std::isfinite(out0) || !std::isfinite(out1)) {
                throw std::runtime_error("Invalid denoised sample");
            }
            output[i0] = primed ? out0 : 0.0f;
            output[i1] = primed ? out1 : 0.0f;
        }
        primed = true;
    }
};

extern "C" CaperDpdfnet *CaperDpdfnetCreate(const char *modelPath) {
    try { return modelPath ? new CaperDpdfnet(modelPath) : nullptr; }
    catch (...) { return nullptr; }
}
extern "C" void CaperDpdfnetDestroy(CaperDpdfnet *engine) { delete engine; }
extern "C" void CaperDpdfnetReset(CaperDpdfnet *engine) { if (engine) engine->reset(); }
extern "C" int CaperDpdfnetProcess(CaperDpdfnet *engine, const float input[480], float output[480]) {
    if (!engine || !input || !output) return 0;
    try { engine->process(input, output); return 1; }
    catch (...) { return 0; }
}
