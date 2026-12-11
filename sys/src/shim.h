#pragma once

#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <variant>
#include <vector>

#include "kickmix/circuit/circuit.h"
#include "kickmix/sim/sim.h"
#include "kickmix/simd/simd.h"
#include "kickmix/util/pop_counter.h"
#include "rust/cxx.h"

namespace kickmix_rs {

/// The word of upstream's per-lane counter, as a type of its own: a
/// `PopCounter<Lanes>` is upstream's counter, not the one below.
struct Lanes : kickmix::b256 {};

/// Whether `word` is all ones.
inline bool every_lane(const kickmix::b256 &word) {
#ifdef __AVX__
    return _mm256_testc_si256(word.v, _mm256_set1_epi64x(-1));
#else
    return (word.u64(0) & word.u64(1) & word.u64(2) & word.u64(3)) == UINT64_MAX;
#endif
}

}  // namespace kickmix_rs

namespace kickmix {

/// The executed-operation counter of `Sim<b256, true>`, in place of
/// upstream's, with upstream's totals.
///
/// Upstream counts every operation in each of the 256 lanes with a
/// bit-sliced counter, which costs about as much as an operation runs. Most
/// operations run in every lane, unconditionally: each adds one to `every`,
/// and only the others go to upstream's per-lane counter. Declared before
/// `Simulator` below instantiates `Sim<b256, true>`, and seen by every file
/// that does, as only this header's includers do.
template <>
struct PopCounter<b256> {
    /// The increments whose mask held in every lane.
    uint64_t every = 0;
    /// Whether `lanes` counted anything since the last `clear`.
    bool some = false;
    /// The increments of the other masks, lane by lane.
    PopCounter<kickmix_rs::Lanes> lanes{};

    void clear() {
        every = 0;
        if (some) {
            lanes.clear();
            some = false;
        }
    }

    inline uint64_t compute_total(size_t k) const {
        return every + (some ? lanes.compute_total(k) : 0);
    }

    inline void masked_increments(const b256 &mask) {
        if (kickmix_rs::every_lane(mask)) {
            every++;
        } else {
            lanes.masked_increments(kickmix_rs::Lanes{mask});
            some = true;
        }
    }
};

}  // namespace kickmix

namespace kickmix_rs {

struct ShotWord;
struct Angle128;

std::unique_ptr<kickmix::Circuit> circuit_from_kmx(rust::Str text);
std::unique_ptr<kickmix::Circuit> circuit_from_kmb(rust::Slice<const uint8_t> data);
std::unique_ptr<kickmix::Circuit> circuit_from_bytes(rust::Slice<const uint8_t> data);
std::unique_ptr<kickmix::Circuit> circuit_clone(const kickmix::Circuit &circuit);
bool circuit_eq(const kickmix::Circuit &a, const kickmix::Circuit &b) noexcept;

std::unique_ptr<std::string> circuit_to_kmx(const kickmix::Circuit &circuit);
std::unique_ptr<std::string> circuit_to_kmb(const kickmix::Circuit &circuit);
std::unique_ptr<std::string> circuit_text_diagram(const kickmix::Circuit &circuit);
std::unique_ptr<std::string> circuit_svg_diagram(const kickmix::Circuit &circuit);
std::unique_ptr<std::string> circuit_html_diagram(const kickmix::Circuit &circuit);
std::unique_ptr<std::string> circuit_flame_chart_svg(const kickmix::Circuit &circuit);

size_t circuit_num_qubits(const kickmix::Circuit &circuit) noexcept;
size_t circuit_num_bits(const kickmix::Circuit &circuit) noexcept;
size_t circuit_num_ops(const kickmix::Circuit &circuit) noexcept;
size_t circuit_num_registers(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint8_t> circuit_register_name(const kickmix::Circuit &circuit, size_t index);
rust::Slice<const uint32_t> circuit_register_contents(const kickmix::Circuit &circuit, size_t index);

rust::Slice<const uint8_t> circuit_op_types(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_qqq0(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_qqq1(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_qqq2(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_qq0(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_qq1(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_q0(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_bc(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint32_t> circuit_b0(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint64_t> circuit_angle_words(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint64_t> circuit_info_tag_end_offsets(const kickmix::Circuit &circuit) noexcept;
rust::Slice<const uint8_t> circuit_info_tag_chars(const kickmix::Circuit &circuit) noexcept;

bool b256_is_avx() noexcept;

/// A batch of 256 shots, with or without executed-operation counters.
///
/// Upstream's `configure_for` and `ensure_big_enough_state_for` move the size
/// counters before an allocation that can throw, so this class sizes the state
/// itself and never calls them.
class Simulator {
  public:
    Simulator(uint64_t seed, bool counting);

    void configure_for(const kickmix::Circuit &circuit);
    void clear_for_shot() noexcept;
    void apply(const kickmix::Circuit &circuit);
    void reseed(uint64_t seed) noexcept;

    bool read_qubit(uint32_t qubit, size_t shot) const;
    bool read_bit(uint32_t bit, size_t shot) const;
    void write_qubit(uint32_t qubit, size_t shot, bool value);
    void write_bit(uint32_t bit, size_t shot, bool value);

    size_t register_len(size_t reg) const;
    void read_register_into(size_t reg, size_t shot, rust::Slice<uint64_t> out) const;
    void write_register(size_t reg, size_t shot, rust::Slice<const uint64_t> value);

    ShotWord qubit_shots(uint32_t qubit) const;
    ShotWord bit_shots(uint32_t bit) const;
    ShotWord or_qubit_shots(rust::Slice<const uint32_t> qubits) const;
    void set_qubit_shots(uint32_t qubit, ShotWord shots);
    void set_bit_shots(uint32_t bit, ShotWord shots);

    Angle128 phase(size_t shot) const;

    void clear_executed() noexcept;
    void add_executed(size_t shots, rust::Slice<uint64_t> ops, rust::Slice<uint64_t> z_pow_levels) const;

  private:
    const kickmix::RegisterData &reg(size_t index) const;

    std::variant<kickmix::Sim<kickmix::b256, false>, kickmix::Sim<kickmix::b256, true>> sim_;
    std::vector<kickmix::RegisterData> registers_;
    uint64_t counted_ops_ = 0;
};

std::unique_ptr<Simulator> simulator_new(uint64_t seed, bool counting);

}  // namespace kickmix_rs
