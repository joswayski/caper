#include "CaperDpdfnet.h"
#include <onnxruntime_cxx_api.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstdlib>
#include <memory>
#include <sstream>
#include <stdexcept>
#include <string>
#include <vector>

namespace {
constexpr int kHop = 480, kN = 960, kBins = 481, kState = 90228;
using Complex = std::complex<double>;

// Flat iterative Stockham mixed-radix FFT for N = 960 (= 2^6 * 3 * 5).
// Immutable twiddle tables are shared across instances; execution uses two
// caller-owned scratch arrays with zero recursion and zero per-hop allocations.
struct FlatFftPlan {
    struct Stage {
        int radix;
        int m;
        int q;
        std::vector<Complex> stageTwiddles; // [radix * m]
        std::vector<Complex> radixTwiddles; // [radix * radix]
    };
    int n;
    std::vector<Stage> stages;

    FlatFftPlan(int length, bool inverse) : n(length) {
        const double sign = inverse ? 1.0 : -1.0;
        const double twoPi = 2.0 * std::acos(-1.0);
        int remaining = length;
        int m = 1;
        while (remaining > 1) {
            int radix = remaining % 2 == 0 ? 2 : remaining % 3 == 0 ? 3 : remaining % 5 == 0 ? 5 : remaining;
            int q = remaining / radix;
            Stage stage{radix, m, q, std::vector<Complex>(radix * m), std::vector<Complex>(radix * radix)};
            for (int j = 0; j < radix; ++j) {
                for (int p = 0; p < m; ++p) {
                    double angle = sign * twoPi * j * p / (radix * m);
                    stage.stageTwiddles[j * m + p] = {std::cos(angle), std::sin(angle)};
                }
                for (int s = 0; s < radix; ++s) {
                    double angle = sign * twoPi * j * s / radix;
                    stage.radixTwiddles[s * radix + j] = {std::cos(angle), std::sin(angle)};
                }
            }
            stages.push_back(std::move(stage));
            m *= radix;
            remaining = q;
        }
    }

    // Transforms `bufA` using `bufB` as scratch and returns pointer to the buffer holding the result.
    const Complex *execute(std::array<Complex, kN> &bufA, std::array<Complex, kN> &bufB) const {
        Complex *src = bufA.data();
        Complex *dst = bufB.data();
        for (const auto &stage : stages) {
            const int r = stage.radix;
            const int m = stage.m;
            const int q = stage.q;
            const Complex *st = stage.stageTwiddles.data();
            const Complex *rt = stage.radixTwiddles.data();
            if (r == 2) {
                for (int k = 0; k < q; ++k) {
                    const Complex *in0 = src + k * m;
                    const Complex *in1 = src + (q + k) * m;
                    Complex *out0 = dst + (k * 2) * m;
                    Complex *out1 = dst + (k * 2 + 1) * m;
                    for (int p = 0; p < m; ++p) {
                        Complex a = in0[p];
                        Complex b = in1[p] * st[m + p];
                        out0[p] = a + b;
                        out1[p] = a - b;
                    }
                }
            } else {
                std::array<Complex, 8> v{};
                for (int k = 0; k < q; ++k) {
                    for (int p = 0; p < m; ++p) {
                        v[0] = src[k * m + p];
                        for (int j = 1; j < r; ++j) {
                            v[j] = src[(j * q + k) * m + p] * st[j * m + p];
                        }
                        for (int s = 0; s < r; ++s) {
                            Complex sum = v[0];
                            const Complex *row = rt + s * r;
                            for (int j = 1; j < r; ++j) {
                                sum += v[j] * row[j];
                            }
                            dst[(k * r + s) * m + p] = sum;
                        }
                    }
                }
            }
            std::swap(src, dst);
        }
        return src;
    }
};

const FlatFftPlan &sharedForwardPlan() {
    static const FlatFftPlan plan(kN, false);
    return plan;
}

const FlatFftPlan &sharedInversePlan() {
    static const FlatFftPlan plan(kN, true);
    return plan;
}

std::vector<float> parseState(const std::string &csv) {
    std::vector<float> values;
    std::istringstream input(csv);
    std::string token;
    while (std::getline(input, token, ',')) values.push_back(std::stof(token));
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
    const FlatFftPlan &forward{sharedForwardPlan()};
    const FlatFftPlan &inverse{sharedInversePlan()};
    std::array<float, kN> analysis{}, ola{}, window{};
    std::array<Complex, kN> fftBufA{}, fftBufB{};
    std::array<float, kBins * 2> spec{};
    std::array<float, kBins * 2> enhanced{};
    std::vector<float> stateA;
    std::vector<float> stateB;
    std::vector<float> initialState;
    std::array<int64_t, 4> specShape{1, 1, kBins, 2};
    std::array<int64_t, 1> stateShape{kState};
    std::vector<int64_t> specOutShape;
    std::vector<int64_t> stateOutShape;
    // Pre-allocated ping-pong tensors eliminate per-hop Ort::Value allocations and 361 KB state memcpy.
    std::array<Ort::Value, 2> inputs0{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> outputs0{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> inputs1{Ort::Value{nullptr}, Ort::Value{nullptr}};
    std::array<Ort::Value, 2> outputs1{Ort::Value{nullptr}, Ort::Value{nullptr}};
    int statePhase = 0;
    bool primed = false;

    explicit CaperDpdfnet(const char *modelPath) {
        options.SetGraphOptimizationLevel(GraphOptimizationLevel::ORT_ENABLE_ALL);
        options.SetIntraOpNumThreads(1);
        session = Ort::Session(sharedEnv(), modelPath, options);
        auto metadata = session.GetModelMetadata();
        auto allocator = Ort::AllocatorWithDefaultOptions();
        auto erb = metadata.LookupCustomMetadataMapAllocated("erb_norm_init", allocator);
        auto spectrum = metadata.LookupCustomMetadataMapAllocated("spec_norm_init", allocator);
        auto normSize = metadata.LookupCustomMetadataMapAllocated("erb_norm_state_size", allocator);
        if (!erb || !spectrum || !normSize) throw std::runtime_error("Missing model state metadata");
        auto erbValues = parseState(erb.get()), specValues = parseState(spectrum.get());
        initialState.assign(kState, 0.f);
        if (std::stoi(normSize.get()) != static_cast<int>(erbValues.size()) ||
            erbValues.size() + specValues.size() > initialState.size())
            throw std::runtime_error("Unexpected model state metadata");
        std::copy(erbValues.begin(), erbValues.end(), initialState.begin());
        std::copy(specValues.begin(), specValues.end(), initialState.begin() + erbValues.size());
        stateA = initialState;
        stateB.assign(kState, 0.f);

        for (int i = 0; i < kN; ++i) {
            double sine = std::sin(std::acos(-1.) * (i + 0.5) / kN);
            window[i] = std::sin(std::acos(-1.) / 2 * sine * sine);
        }
        // First-run graph compilation must not delay a live capture hop. Warm
        // against a separate initial state so it cannot alter live recurrence,
        // and capture the exact output shapes for zero-allocation inference.
        std::array<float, kBins * 2> silence{};
        auto warmState = stateA;
        std::array<Ort::Value, 2> warmInputs{
            Ort::Value::CreateTensor<float>(memory, silence.data(), silence.size(), specShape.data(), specShape.size()),
            Ort::Value::CreateTensor<float>(memory, warmState.data(), warmState.size(), stateShape.data(), stateShape.size())};
        const char *inputNames[] = {"spec", "state_in"}, *outputNames[] = {"spec_e", "state_out"};
        auto warmOutputs = session.Run(Ort::RunOptions{nullptr}, inputNames, warmInputs.data(), 2, outputNames, 2);
        if (warmOutputs.size() != 2 ||
            warmOutputs[0].GetTensorTypeAndShapeInfo().GetElementCount() != kBins * 2 ||
            warmOutputs[1].GetTensorTypeAndShapeInfo().GetElementCount() != kState)
            throw std::runtime_error("Unexpected model output shape");
        specOutShape = warmOutputs[0].GetTensorTypeAndShapeInfo().GetShape();
        stateOutShape = warmOutputs[1].GetTensorTypeAndShapeInfo().GetShape();

        inputs0[0] = Ort::Value::CreateTensor<float>(memory, spec.data(), spec.size(), specShape.data(), specShape.size());
        inputs0[1] = Ort::Value::CreateTensor<float>(memory, stateA.data(), stateA.size(), stateShape.data(), stateShape.size());
        outputs0[0] = Ort::Value::CreateTensor<float>(memory, enhanced.data(), enhanced.size(), specOutShape.data(), specOutShape.size());
        outputs0[1] = Ort::Value::CreateTensor<float>(memory, stateB.data(), stateB.size(), stateOutShape.data(), stateOutShape.size());

        inputs1[0] = Ort::Value::CreateTensor<float>(memory, spec.data(), spec.size(), specShape.data(), specShape.size());
        inputs1[1] = Ort::Value::CreateTensor<float>(memory, stateB.data(), stateB.size(), stateShape.data(), stateShape.size());
        outputs1[0] = Ort::Value::CreateTensor<float>(memory, enhanced.data(), enhanced.size(), specOutShape.data(), specOutShape.size());
        outputs1[1] = Ort::Value::CreateTensor<float>(memory, stateA.data(), stateA.size(), stateOutShape.data(), stateOutShape.size());
    }

    void reset() {
        // Copy in-place so stateA's backing buffer address stays valid for pre-bound Ort::Value tensors.
        std::copy(initialState.begin(), initialState.end(), stateA.begin());
        statePhase = 0;
        analysis.fill(0); ola.fill(0); primed = false;
    }

    void infer() {
        static constexpr const char *kInputNames[] = {"spec", "state_in"};
        static constexpr const char *kOutputNames[] = {"spec_e", "state_out"};
        auto &inputs = statePhase == 0 ? inputs0 : inputs1;
        auto &outputs = statePhase == 0 ? outputs0 : outputs1;
        session.Run(Ort::RunOptions{nullptr}, kInputNames, inputs.data(), 2, kOutputNames, outputs.data(), 2);
        statePhase ^= 1;
    }

    void process(const float input[kHop], float output[kHop]) {
        std::move(analysis.begin() + kHop, analysis.end(), analysis.begin());
        std::copy_n(input, kHop, analysis.begin() + kHop);
        for (int i = 0; i < kN; ++i) fftBufA[i] = {analysis[i] * window[i], 0};
        const Complex *fwd = forward.execute(fftBufA, fftBufB);
        for (int i = 0; i < kBins; ++i) {
            spec[i * 2] = static_cast<float>(fwd[i].real());
            spec[i * 2 + 1] = static_cast<float>(fwd[i].imag());
        }
        infer();
        fftBufA.fill(0);
        for (int i = 0; i < kBins; ++i) fftBufA[i] = {enhanced[i * 2], enhanced[i * 2 + 1]};
        for (int i = 1; i < kBins - 1; ++i) fftBufA[kN - i] = std::conj(fftBufA[i]);
        const Complex *inv = inverse.execute(fftBufA, fftBufB);
        for (int i = 0; i < kHop; ++i) {
            output[i] = ola[i] + static_cast<float>(inv[i].real() / kN) * window[i];
            ola[i] = static_cast<float>(inv[i + kHop].real() / kN) * window[i + kHop];
            if (!std::isfinite(output[i])) throw std::runtime_error("Invalid denoised sample");
            if (!primed) output[i] = 0;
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
