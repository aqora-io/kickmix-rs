#include "kickmix-sys/src/shim.h"

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <random>
#include <sstream>
#include <stdexcept>
#include <string_view>

#include "kickmix-sys/src/lib.rs.h"

namespace kickmix_rs {

namespace {

using Word = kickmix::b256;
using Plain = kickmix::Sim<Word, false>;
using Counting = kickmix::Sim<Word, true>;

constexpr size_t BATCH = 256;
/// Upstream's per-shot counters hold 2**32 carries of 32 counts each.
constexpr uint64_t COUNTER_CAPACITY = (uint64_t{1} << 37) - 64;

static_assert(Plain::BATCH_SIZE == BATCH);
static_assert(sizeof(kickmix::OpType) == 1);
static_assert(sizeof(kickmix::QubitOrBit) == 4);
static_assert(sizeof(kickmix::FixedPrecisionAngle128) == 16);

struct FileCloser {
    void operator()(FILE *file) const noexcept {
        std::fclose(file);
    }
};
using File = std::unique_ptr<FILE, FileCloser>;

/// `data` must not be empty: `fmemopen` rejects a size of zero.
File open_for_reading(rust::Slice<const uint8_t> data) {
    File file(fmemopen(const_cast<uint8_t *>(data.data()), data.size(), "r"));
    if (!file) {
        throw std::runtime_error("could not open the bytes as a file");
    }
    return file;
}

template <typename TWrite>
std::unique_ptr<std::string> written_to_memory(const TWrite &write) {
    char *buffer = nullptr;
    size_t size = 0;
    FILE *file = open_memstream(&buffer, &size);
    if (!file) {
        throw std::runtime_error("could not open a file in memory");
    }
    struct Free {
        char *&buffer;
        ~Free() {
            std::free(buffer);
        }
    } free_buffer{buffer};
    try {
        write(file);
    } catch (...) {
        std::fclose(file);
        throw;
    }
    bool failed = std::ferror(file);
    failed |= std::fclose(file) != 0;
    if (failed) {
        throw std::runtime_error("could not write the circuit to memory");
    }
    return std::make_unique<std::string>(buffer, size);
}

template <typename T, typename U>
rust::Slice<const T> slice_of(const U *data, size_t count) noexcept {
    return rust::Slice<const T>(reinterpret_cast<const T *>(data), count);
}

const kickmix::RegisterData &register_at(const std::vector<kickmix::RegisterData> &registers, size_t index) {
    if (index >= registers.size()) {
        throw std::out_of_range("register index out of range");
    }
    return registers[index];
}

void check_shot(size_t shot) {
    if (shot >= BATCH) {
        throw std::out_of_range("shot index must be below 256");
    }
}

void check_qubit(uint32_t qubit) {
    if (qubit >= kickmix::MAX_NUM_QUBITS) {
        throw std::out_of_range("qubit id out of range");
    }
}

void check_bit(uint32_t bit) {
    if (bit >= kickmix::MAX_NUM_BITS) {
        throw std::out_of_range("bit id out of range");
    }
}

Word zero() noexcept {
    Word word;
    word.clear_to_zero();
    return word;
}

ShotWord to_shots(const Word &word) noexcept {
    ShotWord shots;
    shots.w = {word.u64(0), word.u64(1), word.u64(2), word.u64(3)};
    return shots;
}

/// Grows the state to hold at least the given counts, keeping its contents.
/// Allocates before changing anything, so a failed allocation leaves `sim` valid.
template <typename TSim>
void grow(TSim &sim, size_t min_qubits, size_t min_bits) {
    if (min_qubits > kickmix::MAX_NUM_QUBITS || min_bits > kickmix::MAX_NUM_BITS) {
        throw std::length_error("simulator state too large");
    }
    const size_t old_qubits = sim.num_qubits;
    const size_t old_bits = sim.num_bits;
    if (min_qubits <= old_qubits && min_bits <= old_bits) {
        return;
    }
    const size_t new_qubits = min_qubits > old_qubits ? std::max(old_qubits * 2, min_qubits) : old_qubits;
    const size_t new_bits = min_bits > old_bits ? std::max(old_bits * 2, min_bits) : old_bits;

    std::vector<Word> state(new_qubits + new_bits + 1, zero());
    state[0] = sim.state_block[0];
    std::copy_n(sim.state_block.begin() + 1, old_qubits, state.begin() + 1);
    std::copy_n(sim.state_block.begin() + 1 + old_qubits, old_bits, state.begin() + 1 + new_qubits);
    sim.state_block.swap(state);
    sim.num_qubits = new_qubits;
    sim.num_bits = new_bits;
}

template <typename TSim>
Word load_qubit(const TSim &sim, size_t qubit) noexcept {
    return qubit < sim.num_qubits ? sim.qubit_span()[qubit] : zero();
}

template <typename TSim>
Word load_bit(const TSim &sim, size_t bit) noexcept {
    return bit < sim.num_bits ? sim.bit_span()[bit] : zero();
}

template <typename TSim>
Word load(const TSim &sim, kickmix::QubitOrBit id) noexcept {
    return id.is_qubit() ? load_qubit(sim, id.untagged_id()) : load_bit(sim, id.untagged_id());
}

}  // namespace

std::unique_ptr<kickmix::Circuit> circuit_from_kmx(rust::Str text) {
    return std::make_unique<kickmix::Circuit>(std::string_view(text.data(), text.size()));
}

std::unique_ptr<kickmix::Circuit> circuit_from_kmb(rust::Slice<const uint8_t> data) {
    if (data.empty()) {
        throw std::invalid_argument(
            "File didn't start with the magic bytes identifying a kickmix binary format file.");
    }
    File file = open_for_reading(data);
    return std::make_unique<kickmix::Circuit>(kickmix::Circuit::from_kmb_file(file.get()));
}

std::unique_ptr<kickmix::Circuit> circuit_from_bytes(rust::Slice<const uint8_t> data) {
    if (data.empty()) {
        return std::make_unique<kickmix::Circuit>();
    }
    File file = open_for_reading(data);
    return std::make_unique<kickmix::Circuit>(kickmix::Circuit::from_kmx_or_kmb_file(file.get()));
}

std::unique_ptr<kickmix::Circuit> circuit_clone(const kickmix::Circuit &circuit) {
    return std::make_unique<kickmix::Circuit>(circuit);
}

bool circuit_eq(const kickmix::Circuit &a, const kickmix::Circuit &b) noexcept {
    return a == b;
}

std::unique_ptr<std::string> circuit_to_kmx(const kickmix::Circuit &circuit) {
    return std::make_unique<std::string>(circuit.str());
}

std::unique_ptr<std::string> circuit_to_kmb(const kickmix::Circuit &circuit) {
    return written_to_memory([&](FILE *file) {
        circuit.write_kmb_to(file);
    });
}

std::unique_ptr<std::string> circuit_text_diagram(const kickmix::Circuit &circuit) {
    return std::make_unique<std::string>(circuit.text_diagram());
}

std::unique_ptr<std::string> circuit_svg_diagram(const kickmix::Circuit &circuit) {
    return std::make_unique<std::string>(circuit.svg_diagram());
}

std::unique_ptr<std::string> circuit_html_diagram(const kickmix::Circuit &circuit) {
    return std::make_unique<std::string>(circuit.html_diagram());
}

std::unique_ptr<std::string> circuit_flame_chart_svg(const kickmix::Circuit &circuit) {
    std::stringstream out;
    // The reference qubit count upstream's Python binding uses.
    circuit.write_analysis_svg_to(out, 100);
    return std::make_unique<std::string>(out.str());
}

size_t circuit_num_qubits(const kickmix::Circuit &circuit) noexcept {
    return circuit.num_qubits;
}

size_t circuit_num_bits(const kickmix::Circuit &circuit) noexcept {
    return circuit.num_bits;
}

size_t circuit_num_ops(const kickmix::Circuit &circuit) noexcept {
    return circuit.num_ops;
}

size_t circuit_num_registers(const kickmix::Circuit &circuit) noexcept {
    return circuit.register_data.size();
}

rust::Slice<const uint8_t> circuit_register_name(const kickmix::Circuit &circuit, size_t index) {
    const std::string &name = register_at(circuit.register_data, index).name;
    return slice_of<uint8_t>(name.data(), name.size());
}

rust::Slice<const uint32_t> circuit_register_contents(const kickmix::Circuit &circuit, size_t index) {
    const auto &contents = register_at(circuit.register_data, index).contents;
    return slice_of<uint32_t>(contents.data(), contents.size());
}

rust::Slice<const uint8_t> circuit_op_types(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint8_t>(circuit.op_types, circuit.num_ops);
}

rust::Slice<const uint32_t> circuit_qqq0(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.qqq0, circuit.num_qqq_ops);
}

rust::Slice<const uint32_t> circuit_qqq1(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.qqq1, circuit.num_qqq_ops);
}

rust::Slice<const uint32_t> circuit_qqq2(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.qqq2, circuit.num_qqq_ops);
}

rust::Slice<const uint32_t> circuit_qq0(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.qq0, circuit.num_qq_ops);
}

rust::Slice<const uint32_t> circuit_qq1(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.qq1, circuit.num_qq_ops);
}

rust::Slice<const uint32_t> circuit_q0(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.q0, circuit.num_q_ops);
}

rust::Slice<const uint32_t> circuit_bc(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.bc, circuit.num_c_ops);
}

rust::Slice<const uint32_t> circuit_b0(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint32_t>(circuit.b0, circuit.num_b_ops);
}

rust::Slice<const uint64_t> circuit_angle_words(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint64_t>(circuit.angles, circuit.num_angle_ops * 2);
}

rust::Slice<const uint64_t> circuit_info_tag_end_offsets(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint64_t>(circuit.info_tag_end_offsets, circuit.num_info_tags);
}

rust::Slice<const uint8_t> circuit_info_tag_chars(const kickmix::Circuit &circuit) noexcept {
    return slice_of<uint8_t>(circuit.info_tag_chars, circuit.num_info_tag_chars);
}

bool b256_is_avx() noexcept {
#ifdef __AVX__
    return true;
#else
    return false;
#endif
}

Simulator::Simulator(uint64_t seed, bool counting) : sim_(std::in_place_type<Plain>, std::mt19937_64(seed)) {
    if (counting) {
        sim_.emplace<Counting>(std::mt19937_64(seed));
    }
}

const kickmix::RegisterData &Simulator::reg(size_t index) const {
    return register_at(registers_, index);
}

void Simulator::configure_for(const kickmix::Circuit &circuit) {
    std::vector<kickmix::RegisterData> registers = circuit.register_data;
    // The state covers every register element, so register writes never grow it.
    size_t num_qubits = circuit.num_qubits;
    size_t num_bits = circuit.num_bits;
    for (const auto &r : registers) {
        for (kickmix::QubitOrBit id : r.contents) {
            size_t &count = id.is_qubit() ? num_qubits : num_bits;
            count = std::max(count, size_t{id.untagged_id()} + 1);
        }
    }
    std::visit(
        [&](auto &sim) {
            grow(sim, num_qubits, num_bits);
            sim.clear_for_shot();
        },
        sim_);
    registers_.swap(registers);
}

void Simulator::clear_for_shot() noexcept {
    std::visit(
        [](auto &sim) {
            sim.clear_for_shot();
        },
        sim_);
}

void Simulator::apply(const kickmix::Circuit &circuit) {
    std::visit(
        [&](auto &sim) {
            grow(sim, circuit.num_qubits, circuit.num_bits);
        },
        sim_);
    if (std::holds_alternative<Counting>(sim_)) {
        if (circuit.num_ops > COUNTER_CAPACITY - counted_ops_) {
            throw std::overflow_error("too many operations since the executed counters were cleared");
        }
        counted_ops_ += circuit.num_ops;
    }
    std::visit(
        [&](auto &sim) {
            sim.apply(circuit);
        },
        sim_);
}

void Simulator::reseed(uint64_t seed) noexcept {
    std::visit(
        [&](auto &sim) {
            sim.rng.seed(seed);
            sim.chacha_rng.randomize(sim.rng);
        },
        sim_);
}

bool Simulator::read_qubit(uint32_t qubit, size_t shot) const {
    check_qubit(qubit);
    check_shot(shot);
    return std::visit(
        [&](const auto &sim) {
            return load_qubit(sim, qubit).bit(shot);
        },
        sim_);
}

bool Simulator::read_bit(uint32_t bit, size_t shot) const {
    check_bit(bit);
    check_shot(shot);
    return std::visit(
        [&](const auto &sim) {
            return load_bit(sim, bit).bit(shot);
        },
        sim_);
}

void Simulator::write_qubit(uint32_t qubit, size_t shot, bool value) {
    check_qubit(qubit);
    check_shot(shot);
    std::visit(
        [&](auto &sim) {
            grow(sim, size_t{qubit} + 1, 0);
            sim.qubit_span()[qubit].set_bit(shot, value);
        },
        sim_);
}

void Simulator::write_bit(uint32_t bit, size_t shot, bool value) {
    check_bit(bit);
    check_shot(shot);
    std::visit(
        [&](auto &sim) {
            grow(sim, 0, size_t{bit} + 1);
            sim.bit_span()[bit].set_bit(shot, value);
        },
        sim_);
}

size_t Simulator::register_len(size_t index) const {
    return reg(index).contents.size();
}

void Simulator::read_register_into(size_t index, size_t shot, rust::Slice<uint64_t> out) const {
    const auto &contents = reg(index).contents;
    check_shot(shot);
    if (out.size() != (contents.size() + 63) / 64) {
        throw std::invalid_argument("the buffer must hold ceil(register bits / 64) words");
    }
    std::fill(out.begin(), out.end(), 0);
    std::visit(
        [&](const auto &sim) {
            for (size_t k = 0; k < contents.size(); k++) {
                out[k / 64] |= uint64_t{load(sim, contents[k]).bit(shot)} << (k % 64);
            }
        },
        sim_);
}

void Simulator::write_register(size_t index, size_t shot, rust::Slice<const uint64_t> value) {
    const auto &contents = reg(index).contents;
    check_shot(shot);
    const size_t n = contents.size();
    if (value.size() != (n + 63) / 64) {
        throw std::invalid_argument("the value must hold ceil(register bits / 64) words");
    }
    if (n % 64 != 0 && (value[n / 64] >> (n % 64)) != 0) {
        throw std::invalid_argument("the value has bits above the register's width");
    }
    std::visit(
        [&](auto &sim) {
            for (size_t k = 0; k < n; k++) {
                sim.val_for(contents[k]).set_bit(shot, (value[k / 64] >> (k % 64)) & 1);
            }
        },
        sim_);
}

ShotWord Simulator::qubit_shots(uint32_t qubit) const {
    check_qubit(qubit);
    return std::visit(
        [&](const auto &sim) {
            return to_shots(load_qubit(sim, qubit));
        },
        sim_);
}

ShotWord Simulator::bit_shots(uint32_t bit) const {
    check_bit(bit);
    return std::visit(
        [&](const auto &sim) {
            return to_shots(load_bit(sim, bit));
        },
        sim_);
}

ShotWord Simulator::or_qubit_shots(rust::Slice<const uint32_t> qubits) const {
    for (uint32_t qubit : qubits) {
        check_qubit(qubit);
    }
    return std::visit(
        [&](const auto &sim) {
            Word any = zero();
            for (uint32_t qubit : qubits) {
                any |= load_qubit(sim, qubit);
            }
            return to_shots(any);
        },
        sim_);
}

void Simulator::set_qubit_shots(uint32_t qubit, ShotWord shots) {
    check_qubit(qubit);
    std::visit(
        [&](auto &sim) {
            grow(sim, size_t{qubit} + 1, 0);
            sim.qubit_span()[qubit] = Word::from_u64s(shots.w);
        },
        sim_);
}

void Simulator::set_bit_shots(uint32_t bit, ShotWord shots) {
    check_bit(bit);
    std::visit(
        [&](auto &sim) {
            grow(sim, 0, size_t{bit} + 1);
            sim.bit_span()[bit] = Word::from_u64s(shots.w);
        },
        sim_);
}

Angle128 Simulator::phase(size_t shot) const {
    check_shot(shot);
    const kickmix::FixedPrecisionAngle128 angle = std::visit(
        [&](const auto &sim) {
            return sim.read_shot_phase(shot);
        },
        sim_);
    return Angle128{angle.words[0], angle.words[1]};
}

void Simulator::clear_executed() noexcept {
    if (auto *sim = std::get_if<Counting>(&sim_)) {
        for (auto &counter : sim->new_op_counters) {
            counter.clear();
        }
        for (auto &counter : sim->z_pow_level_counters) {
            counter.clear();
        }
    }
    counted_ops_ = 0;
}

void Simulator::add_executed(size_t shots, rust::Slice<uint64_t> ops, rust::Slice<uint64_t> z_pow_levels) const {
    const auto *sim = std::get_if<Counting>(&sim_);
    if (!sim) {
        throw std::logic_error("this simulator does not count executed operations");
    }
    if (shots > BATCH) {
        throw std::out_of_range("shots must be at most 256");
    }
    if (ops.size() != sim->new_op_counters.size() || z_pow_levels.size() != sim->z_pow_level_counters.size()) {
        throw std::invalid_argument("the count buffers must hold 256 and 129 entries");
    }
    // What ran in every lane ran in each shot; the rest is counted lane by
    // lane.
    auto total = [shots](const kickmix::PopCounter<Word> &counter) {
        uint64_t sum = counter.every * shots;
        if (counter.some) {
            for (size_t k = 0; k < shots; k++) {
                sum += counter.lanes.compute_total(k);
            }
        }
        return sum;
    };
    // Only real operation types are ever counted: `apply` throws on the rest.
    for (kickmix::OpType kind : kickmix::OP_TYPE_TABLE) {
        ops[static_cast<uint8_t>(kind)] += total(sim->new_op_counters[static_cast<uint8_t>(kind)]);
    }
    for (size_t level = 0; level < z_pow_levels.size(); level++) {
        z_pow_levels[level] += total(sim->z_pow_level_counters[level]);
    }
}

std::unique_ptr<Simulator> simulator_new(uint64_t seed, bool counting) {
    return std::make_unique<Simulator>(seed, counting);
}

}  // namespace kickmix_rs
