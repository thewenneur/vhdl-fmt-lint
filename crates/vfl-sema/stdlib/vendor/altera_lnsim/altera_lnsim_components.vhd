-- Declarations of commonly used Intel (Altera) altera_lnsim functions, written for
-- vhdl-fmt-lint's name resolution from Intel's public IP user guides.
-- Ports and the parameters most often set; what is not declared here is
-- not checked. Not for simulation or synthesis: those use the vendor's own
-- library.
library ieee;
use ieee.std_logic_1164.all;

package altera_lnsim_components is

  component altera_pll
    generic (
      fractional_vco_multiplier : string := "false";
      reference_clock_frequency : string := "0 ps";
      operation_mode : string := "direct";
      number_of_clocks : natural := 1;
      output_clock_frequency0 : string := "0 MHz";
      phase_shift0 : string := "0 ps";
      duty_cycle0 : natural := 50;
      output_clock_frequency1 : string := "0 MHz";
      phase_shift1 : string := "0 ps";
      duty_cycle1 : natural := 50;
      output_clock_frequency2 : string := "0 MHz";
      phase_shift2 : string := "0 ps";
      duty_cycle2 : natural := 50;
      output_clock_frequency3 : string := "0 MHz";
      phase_shift3 : string := "0 ps";
      duty_cycle3 : natural := 50;
      output_clock_frequency4 : string := "0 MHz";
      phase_shift4 : string := "0 ps";
      duty_cycle4 : natural := 50;
      output_clock_frequency5 : string := "0 MHz";
      phase_shift5 : string := "0 ps";
      duty_cycle5 : natural := 50;
      output_clock_frequency6 : string := "0 MHz";
      phase_shift6 : string := "0 ps";
      duty_cycle6 : natural := 50;
      output_clock_frequency7 : string := "0 MHz";
      phase_shift7 : string := "0 ps";
      duty_cycle7 : natural := 50;
      output_clock_frequency8 : string := "0 MHz";
      phase_shift8 : string := "0 ps";
      duty_cycle8 : natural := 50;
      output_clock_frequency9 : string := "0 MHz";
      phase_shift9 : string := "0 ps";
      duty_cycle9 : natural := 50;
      output_clock_frequency10 : string := "0 MHz";
      phase_shift10 : string := "0 ps";
      duty_cycle10 : natural := 50;
      output_clock_frequency11 : string := "0 MHz";
      phase_shift11 : string := "0 ps";
      duty_cycle11 : natural := 50;
      output_clock_frequency12 : string := "0 MHz";
      phase_shift12 : string := "0 ps";
      duty_cycle12 : natural := 50;
      output_clock_frequency13 : string := "0 MHz";
      phase_shift13 : string := "0 ps";
      duty_cycle13 : natural := 50;
      output_clock_frequency14 : string := "0 MHz";
      phase_shift14 : string := "0 ps";
      duty_cycle14 : natural := 50;
      output_clock_frequency15 : string := "0 MHz";
      phase_shift15 : string := "0 ps";
      duty_cycle15 : natural := 50;
      output_clock_frequency16 : string := "0 MHz";
      phase_shift16 : string := "0 ps";
      duty_cycle16 : natural := 50;
      output_clock_frequency17 : string := "0 MHz";
      phase_shift17 : string := "0 ps";
      duty_cycle17 : natural := 50;
      pll_type : string := "General";
      pll_subtype : string := "General"
    );
    port (
      refclk : in std_logic := '0';
      rst : in std_logic := '0';
      fbclk : in std_logic := '0';
      outclk : out std_logic_vector(number_of_clocks - 1 downto 0);
      locked : out std_logic;
      fboutclk : out std_logic;
      phase_en : in std_logic := '0';
      updn : in std_logic := '0';
      cntsel : in std_logic_vector(4 downto 0) := (others => '0');
      scanclk : in std_logic := '0';
      phase_done : out std_logic
    );
  end component;

  component altera_syncram
    generic (
      address_aclr_a : string := "NONE";
      address_aclr_b : string := "NONE";
      address_reg_b : string := "CLOCK1";
      byte_size : natural := 8;
      clock_enable_input_a : string := "NORMAL";
      clock_enable_input_b : string := "NORMAL";
      clock_enable_output_a : string := "NORMAL";
      clock_enable_output_b : string := "NORMAL";
      init_file : string := "UNUSED";
      intended_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altera_syncram";
      numwords_a : natural := 0;
      numwords_b : natural := 0;
      operation_mode : string := "BIDIR_DUAL_PORT";
      outdata_aclr_a : string := "NONE";
      outdata_aclr_b : string := "NONE";
      outdata_reg_a : string := "UNREGISTERED";
      outdata_reg_b : string := "UNREGISTERED";
      power_up_uninitialized : string := "FALSE";
      ram_block_type : string := "AUTO";
      read_during_write_mode_mixed_ports : string := "DONT_CARE";
      read_during_write_mode_port_a : string := "NEW_DATA_NO_NBE_READ";
      read_during_write_mode_port_b : string := "NEW_DATA_NO_NBE_READ";
      width_a : natural := 1;
      width_b : natural := 1;
      width_byteena_a : natural := 1;
      width_byteena_b : natural := 1;
      widthad_a : natural := 1;
      widthad_b : natural := 1;
      wrcontrol_wraddress_reg_b : string := "CLOCK1"
    );
    port (
      aclr0 : in std_logic := '0';
      aclr1 : in std_logic := '0';
      address_a : in std_logic_vector(widthad_a - 1 downto 0);
      address_b : in std_logic_vector(widthad_b - 1 downto 0) := (others => '1');
      addressstall_a : in std_logic := '0';
      addressstall_b : in std_logic := '0';
      byteena_a : in std_logic_vector(width_byteena_a - 1 downto 0) := (others => '1');
      byteena_b : in std_logic_vector(width_byteena_b - 1 downto 0) := (others => '1');
      clock0 : in std_logic := '1';
      clock1 : in std_logic := '1';
      clocken0 : in std_logic := '1';
      clocken1 : in std_logic := '1';
      clocken2 : in std_logic := '1';
      clocken3 : in std_logic := '1';
      data_a : in std_logic_vector(width_a - 1 downto 0) := (others => '1');
      data_b : in std_logic_vector(width_b - 1 downto 0) := (others => '1');
      eccstatus : out std_logic_vector(2 downto 0);
      q_a : out std_logic_vector(width_a - 1 downto 0);
      q_b : out std_logic_vector(width_b - 1 downto 0);
      rden_a : in std_logic := '1';
      rden_b : in std_logic := '1';
      wren_a : in std_logic := '0';
      wren_b : in std_logic := '0'
    );
  end component;

  component altera_mult_add
    generic (
      number_of_multipliers : natural := 1;
      width_a : natural := 1;
      width_b : natural := 1;
      width_c : natural := 1;
      width_result : natural := 1;
      representation_a : string := "UNSIGNED";
      representation_b : string := "UNSIGNED";
      multiplier1_direction : string := "ADD";
      multiplier3_direction : string := "ADD";
      input_register_a0 : string := "UNREGISTERED";
      input_register_b0 : string := "UNREGISTERED";
      output_register : string := "UNREGISTERED";
      selected_device_family : string := "unused";
      lpm_hint : string := "UNUSED";
      lpm_type : string := "altera_mult_add"
    );
    port (
      aclr0 : in std_logic := '0';
      aclr1 : in std_logic := '0';
      clock0 : in std_logic := '1';
      clock1 : in std_logic := '1';
      clock2 : in std_logic := '1';
      dataa : in std_logic_vector(width_a * number_of_multipliers - 1 downto 0);
      datab : in std_logic_vector(width_b * number_of_multipliers - 1 downto 0) := (others => '0');
      datac : in std_logic_vector(width_c * number_of_multipliers - 1 downto 0) := (others => '0');
      ena0 : in std_logic := '1';
      ena1 : in std_logic := '1';
      ena2 : in std_logic := '1';
      result : out std_logic_vector(width_result - 1 downto 0);
      signa : in std_logic := '0';
      signb : in std_logic := '0'
    );
  end component;

end package altera_lnsim_components;
