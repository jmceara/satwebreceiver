// SPDX-License-Identifier: GPL-3.0-or-later
//
// Synthetic SoapySDR module: a receiver that does not exist, for running the tests of
// `tests/hw_soapysdr.rs` through the real SoapySDR library without hardware. Test use only: it is
// not part of any build of the station. Build and use (Linux):
//
//   mkdir -p /tmp/swr-soapy && g++ -std=c++11 -shared -fPIC -o /tmp/swr-soapy/libsynthetic.so
//       crates/swr-sdr-hal/tests/soapysdr_module/synthetic.cpp -lSoapySDR
//   SOAPY_SDR_PLUGIN_PATH=/tmp/swr-soapy SWR_HW_DEVICE=SWRTEST1 cargo test -p swr-sdr-hal
//       --features driver-soapysdr --test hw_soapysdr -- --ignored hw_ --nocapture --test-threads 1

#include <SoapySDR/Device.hpp>
#include <SoapySDR/Errors.hpp>
#include <SoapySDR/Registry.hpp>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

namespace {

typedef std::chrono::steady_clock Clock;

const size_t MTU = 8192;

class Synthetic : public SoapySDR::Device
{
public:
    size_t getNumChannels(const int direction) const { return direction == SOAPY_SDR_RX ? 1 : 0; }

    std::vector<std::string> getStreamFormats(const int, const size_t) const { return {"CS16", "CF32"}; }

    SoapySDR::Stream *setupStream(const int direction, const std::string &format,
        const std::vector<size_t> &, const SoapySDR::Kwargs &)
    {
        if (direction != SOAPY_SDR_RX) throw std::runtime_error("receive only");
        if (format != "CS16" && format != "CF32") throw std::runtime_error("format " + format);
        floats = format == "CF32";
        return reinterpret_cast<SoapySDR::Stream *>(this);
    }
    void closeStream(SoapySDR::Stream *) { active = false; }
    size_t getStreamMTU(SoapySDR::Stream *) const { return MTU; }

    int activateStream(SoapySDR::Stream *, const int, const long long, const size_t)
    {
        active = true;
        start = Clock::now();
        given = 0;
        return 0;
    }
    int deactivateStream(SoapySDR::Stream *, const int, const long long)
    {
        active = false;
        return 0;
    }

    // Samples of a counter, given no faster than the sample rate.
    int readStream(SoapySDR::Stream *, void *const *buffs, const size_t numElems, int &flags,
        long long &, const long timeoutUs)
    {
        flags = 0;
        const size_t count = std::min(numElems, MTU);
        const Clock::time_point due = start
            + std::chrono::duration_cast<Clock::duration>(
                std::chrono::duration<double>(double(given + count) / rate));
        const Clock::time_point limit = Clock::now() + std::chrono::microseconds(timeoutUs);
        std::this_thread::sleep_until(std::min(due, limit));
        if (!active || due > limit) return SOAPY_SDR_TIMEOUT;
        for (size_t i = 0; i < count; i++)
        {
            const int16_t value = int16_t(given + i);
            if (floats)
            {
                float *out = static_cast<float *>(buffs[0]) + 2 * i;
                out[0] = out[1] = float(value) / 32768.0f;
            }
            else
            {
                int16_t *out = static_cast<int16_t *>(buffs[0]) + 2 * i;
                out[0] = out[1] = value;
            }
        }
        given += count;
        return int(count);
    }

    std::vector<std::string> listGains(const int, const size_t) const { return {"LNA", "VGA"}; }
    bool hasGainMode(const int, const size_t) const { return true; }
    void setGainMode(const int, const size_t, const bool) {}
    void setGain(const int, const size_t, const std::string &name, const double value)
    {
        (name == "LNA" ? lna : vga) = value;
    }
    double getGain(const int, const size_t, const std::string &name) const
    {
        return name == "LNA" ? lna : vga;
    }
    SoapySDR::Range getGainRange(const int, const size_t, const std::string &name) const
    {
        return name == "LNA" ? SoapySDR::Range(0, 40, 8) : SoapySDR::Range(0, 62, 2);
    }
    using SoapySDR::Device::getGain;
    using SoapySDR::Device::getGainRange;
    using SoapySDR::Device::setGain;

    void setFrequency(const int, const size_t, const double hz, const SoapySDR::Kwargs &) { frequency = hz; }
    double getFrequency(const int, const size_t) const { return frequency; }
    SoapySDR::RangeList getFrequencyRange(const int, const size_t) const
    {
        return {SoapySDR::Range(1e6, 6e9)};
    }

    void setSampleRate(const int, const size_t, const double value) { rate = value; }
    double getSampleRate(const int, const size_t) const { return rate; }
    std::vector<double> listSampleRates(const int, const size_t) const { return {1e6, 2e6}; }

    void setBandwidth(const int, const size_t, const double value) { bandwidth = value; }
    double getBandwidth(const int, const size_t) const { return bandwidth; }
    std::vector<double> listBandwidths(const int, const size_t) const { return {1.75e6, 2.5e6}; }

    SoapySDR::ArgInfoList getSettingInfo(void) const
    {
        SoapySDR::ArgInfo bias;
        bias.key = "biastee";
        bias.value = "false";
        bias.type = SoapySDR::ArgInfo::BOOL;
        return {bias};
    }
    void writeSetting(const std::string &key, const std::string &value)
    {
        if (key != "biastee" || (value != "true" && value != "false"))
            throw std::runtime_error("setting " + key + "=" + value);
    }

private:
    bool active = false;
    bool floats = false;
    Clock::time_point start;
    unsigned long long given = 0;
    double lna = 0, vga = 0, frequency = 1e6, rate = 1e6, bandwidth = 1.75e6;
};

SoapySDR::KwargsList find(const SoapySDR::Kwargs &)
{
    SoapySDR::Kwargs unit;
    unit["label"] = "Synthetic test module, not a receiver";
    unit["serial"] = "SWRTEST1";
    return {unit};
}

SoapySDR::Device *make(const SoapySDR::Kwargs &) { return new Synthetic(); }

SoapySDR::Registry registration("swrsynthetic", &find, &make, SOAPY_SDR_ABI_VERSION);

} // namespace
