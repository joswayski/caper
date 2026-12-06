#include "CaperDpdfnet.h"
#include <onnxruntime_cxx_api.h>
#include <algorithm>
#include <array>
#include <cmath>
#include <complex>
#include <cstdlib>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

namespace {
constexpr int kHop = 480, kN = 960, kBins = 481, kState = 90228;
using Complex = std::complex<double>;

// Same 960-point mixed-radix transform as the browser DPDFNet stream, computed
// with an iterative Stockham auto-sort plan shared across instances.
struct FlatFFT {
    static constexpr std::array<int, 8> kRadices{2, 2, 2, 2, 2, 2, 3, 5};
    struct Stage {
        int radix;
        int m;
        int q;
        std::vector<Complex> twiddles; // [j * radix + p]
        std::vector<Complex> dft;      // [u * radix + p]
    };
    std::vector<Stage> stages;

    explicit FlatFFT(bool inverse) {
        const double sign = inverse ? 1.0 : -1.0;
        const double twoPi = 2.0 * std::acos(-1.0);
        int m = 1;
        stages.reserve(kRadices.size());
        for (int r : kRadices) {
            Stage stage;
            stage.radix = r;
            stage.m = m;
            stage.q = kN / (m * r);
            stage.twiddles.resize(static_cast<size_t>(m) * r);
            for (int j = 0; j < m; ++j) {
                for (int p = 0; p < r; ++p) {
                    double angle = sign * twoPi * p * j / (r * m);
                    stage.twiddles[j * r + p] = {std::cos(angle), std::sin(angle)};
                }
            }
            stage.dft.resize(static_cast<size_t>(r) * r);
            for (int u = 0; u < r; ++u) {
                for (int p = 0; p < r; ++p) {
                    double angle = sign * twoPi * p * u / r;
                    stage.dft[u * r + p] = {std::cos(angle), std::sin(angle)};
                }
            }
            stages.push_back(std::move(stage));
            m *= r;
        }
    }

    // Writes result into dst (scratch must be distinct from dst and src).
    void execute(const Complex *src, Complex *dst, Complex *scratch) const {
        // 8 stages (even): stage 0 reads src -> scratch, ..., stage 7 writes dst.
        const Complex *in = src;
        Complex *out = scratch;
        for (const auto &st : stages) {
            const int r = st.radix, m = st.m, q = st.q;
            if (r == 2) {
                for (int k = 0; k < q; ++k) {
                    const int in0 = k * m;
                    const int in1 = (q + k) * m;
                    const int out0 = (k * 2) * m;
                    const int out1 = (k * 2 + 1) * m;
                    for (int j = 0; j < m; ++j) {
                        Complex a = in[in0 + j];
                        Complex b = in[in1 + j] * st.twiddles[j * 2 + 1];
                        out[out0 + j] = a + b;
                        out[out1 + j] = a - b;
                    }
                }
            } else {
                Complex vals[5];
                for (int k = 0; k < q; ++k) {
                    for (int j = 0; j < m; ++j) {
                        for (int p = 0; p < r; ++p) {
                            vals[p] = in[(p * q + k) * m + j] * st.twiddles[j * r + p];
                        }
                        for (int u = 0; u < r; ++u) {
                            Complex sum = 0;
                            for (int p = 0; p < r; ++p) {
                                sum += vals[p] * st.dft[u * r + p];
                            }
                            out[(k * r + u) * m + j] = sum;
                        }
                    }
                }
            }
            in = out;
            out = (out == scratch) ? dst : scratch;
        }
    }
};

const FlatFFT &sharedForwardFFT() {
    static const FlatFFT plan(false);
    return plan;
}

const FlatFFT &sharedInverseFFT() {
    static const FlatFFT plan(true);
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
    Ort::RunOptions runOptions{nullptr};
    std::array<float, kN> analysis{}, ola{}, window{};
    std::array<Complex, kN> time{}, frequency{}, fftOut{}, fftScratch{};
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
        initialState.assign(kState, 0);
        if (std::stoi(normSize.get()) != static_cast<int>(erbValues.size()) ||
            erbValues.size() + specValues.size() > initialState.size())
            throw std::runtime_error("Unexpected model state metadata");
        std::copy(erbValues.begin(), erbValues.end(), initialState.begin());
        std::copy(specValues.begin(), specValues.end(), initialState.begin() + erbValues.size());
        stateA.assign(kState, 0);
        stateB.assign(kState, 0);
        std::copy(initialState.begin(), initialState.end(), stateA.begin());
        for (int i = 0; i < kN; ++i) {
            double sine = std::sin(std::acos(-1.) * (i + 0.5) / kN);
            window[i] = std::sin(std::acos(-1.) / 2 * sine * sine);
        }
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
        std::move(analysis.begin() + kHop, analysis.end(), analysis.begin());
        std::copy_n(input, kHop, analysis.begin() + kHop);
        for (int i = 0; i < kN; ++i) time[i] = {analysis[i] * window[i], 0};
        sharedForwardFFT().execute(time.data(), fftOut.data(), fftScratch.data());
        for (int i = 0; i < kBins; ++i) {
            spec[i * 2] = static_cast<float>(fftOut[i].real());
            spec[i * 2 + 1] = static_cast<float>(fftOut[i].imag());
        }
        inferStep();
        for (int i = 0; i < kBins; ++i) frequency[i] = {enhanced[i * 2], enhanced[i * 2 + 1]};
        for (int i = 1; i < kBins - 1; ++i) frequency[kN - i] = std::conj(frequency[i]);
        sharedInverseFFT().execute(frequency.data(), fftOut.data(), fftScratch.data());
        for (int i = 0; i < kHop; ++i) {
            output[i] = ola[i] + static_cast<float>(fftOut[i].real() / kN) * window[i];
            ola[i] = static_cast<float>(fftOut[i + kHop].real() / kN) * window[i + kHop];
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
